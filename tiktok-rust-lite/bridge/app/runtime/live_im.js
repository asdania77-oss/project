'use strict';

module.exports = function createLiveImRuntime(ctx) {
  const {
    TIKTOK_STUDIO_AID,
    app,
    buildImFetchUrl,
    buildImWebSocketUrl,
    createWebcastImCodec,
    crypto,
    debugBridgeCatch,
    getInstalledStudioVersion,
    net,
    sendEvent,
    session,
    state,
    syncSessionCookiesAcrossDomains,
    tls,
    ttFetchBinary,
  } = ctx;

// Anti-suspend safeguard: exponential backoff with jitter for every
// reconnect/retry, and a long pause when TikTok answers 403/429 instead
// of retrying blindly. Inbound WS push stays instant; only outbound
// request rhythm is paced so the account never looks like a spam bot.
function safeguardBackoffMs(attempt, baseMs, capMs) {
  const grown = Math.min(capMs, baseMs * Math.pow(2, Math.min(attempt, 10)));
  return Math.round(grown + Math.random() * grown * 0.25);
}
const SAFEGUARD_POLL_MIN_MS = 1000; // poll fallback cap: <=60 req/min
const SAFEGUARD_POLL_MAX_MS = 5000;
const SAFEGUARD_RATE_LIMIT_PAUSE_MS = 120000;

function buildWsClientFrame(opcode, payloadBuf) {
  const data = Buffer.isBuffer(payloadBuf) ? payloadBuf : Buffer.from(payloadBuf || '');
  const len = data.length;
  let headerLen = 2;
  if (len >= 126 && len <= 65535) headerLen += 2;
  else if (len > 65535) headerLen += 8;

  const mask = crypto.randomBytes(4);
  const frame = Buffer.allocUnsafe(headerLen + 4 + len);
  frame[0] = 0x80 | (opcode & 0x0f);
  if (len < 126) {
    frame[1] = 0x80 | len;
  } else if (len <= 65535) {
    frame[1] = 0x80 | 126;
    frame.writeUInt16BE(len, 2);
  } else {
    frame[1] = 0x80 | 127;
    frame.writeBigUInt64BE(BigInt(len), 2);
  }
  mask.copy(frame, headerLen);
  for (let i = 0; i < len; i++) {
    frame[headerLen + 4 + i] = data[i] ^ mask[i & 3];
  }
  return frame;
}

function connectImWebSocket(wsUrl, extraHeaders, handlers) {
  const u = new URL(wsUrl);
  const isSecure = u.protocol === 'wss:';
  const port = Number(u.port) || (isSecure ? 443 : 80);
  const host = u.hostname;
  const hostHeader = u.port ? `${host}:${u.port}` : host;
  const wsKey = crypto.randomBytes(16).toString('base64');
  const expectedAccept = crypto
    .createHash('sha1')
    .update(wsKey + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11')
    .digest('base64');

  let upgraded = false;
  let closed = false;
  let recvBuf = Buffer.alloc(0);
  let fragChunks = [];
  let fragBytes = 0;
  const MAX_WS_PAYLOAD = 4 * 1024 * 1024;

  const sock = isSecure
    ? tls.connect({ host, port, servername: host })
    : net.connect({ host, port });
  // Comments are tiny, latency-critical frames: disable Nagle so a chat
  // message is never held back waiting to coalesce with the next packet.
  if (typeof sock.setNoDelay === 'function') sock.setNoDelay(true);
  sock.setTimeout(35000);

  function finishClose(err) {
    if (closed) return;
    closed = true;
    try {
      sock.destroy();
    } catch {
      // Best-effort TLS socket teardown during WS shutdown.
    }
    if (err && handlers.onError) handlers.onError(err);
    if (handlers.onClose) handlers.onClose();
  }

  sock.on(isSecure ? 'secureConnect' : 'connect', () => {
    const reqPath = `${u.pathname || '/'}${u.search || ''}`;
    const lines = [
      `GET ${reqPath} HTTP/1.1`,
      `Host: ${hostHeader}`,
      'Upgrade: websocket',
      'Connection: Upgrade',
      `Sec-WebSocket-Key: ${wsKey}`,
      'Sec-WebSocket-Version: 13',
      'Origin: https://www.tiktok.com',
    ];
    for (const [k, v] of Object.entries(extraHeaders || {})) {
      if (v) lines.push(`${k}: ${v}`);
    }
    lines.push('', '');
    sock.write(lines.join('\r\n'));
  });

  function drainFrames() {
    while (!closed && recvBuf.length >= 2) {
      const b0 = recvBuf[0];
      const b1 = recvBuf[1];
      const fin = (b0 & 0x80) !== 0;
      const opcode = b0 & 0x0f;
      const masked = (b1 & 0x80) !== 0;
      let payloadLen = b1 & 0x7f;
      let offset = 2;
      if (payloadLen === 126) {
        if (recvBuf.length < 4) return;
        payloadLen = recvBuf.readUInt16BE(2);
        offset = 4;
      } else if (payloadLen === 127) {
        if (recvBuf.length < 10) return;
        const bigLen = recvBuf.readBigUInt64BE(2);
        if (bigLen > BigInt(MAX_WS_PAYLOAD)) {
          finishClose(new Error('WebSocket frame exceeded max payload size'));
          return;
        }
        payloadLen = Number(bigLen);
        offset = 10;
      }
      const maskLen = masked ? 4 : 0;
      const totalLen = offset + maskLen + payloadLen;
      if (recvBuf.length < totalLen) return;

      let payload = recvBuf.subarray(offset + maskLen, totalLen);
      if (masked) {
        const maskKey = recvBuf.subarray(offset, offset + 4);
        const unmasked = Buffer.allocUnsafe(payloadLen);
        for (let i = 0; i < payloadLen; i++) {
          unmasked[i] = payload[i] ^ maskKey[i & 3];
        }
        payload = unmasked;
      } else {
        payload = Buffer.from(payload);
      }
      if (recvBuf.length === totalLen) {
        recvBuf = Buffer.alloc(0);
      } else {
        const rem = recvBuf.subarray(totalLen);
        recvBuf = rem.length <= 4096 && totalLen >= 16384 ? Buffer.from(rem) : rem;
      }

      if (opcode === 0x8) {
        fragChunks = [];
        fragBytes = 0;
        finishClose(null);
        return;
      }
      if (opcode === 0x9) {
        try {
          sock.write(buildWsClientFrame(0x0a, payload));
        } catch (err) {
          debugBridgeCatch('ws.pongWrite', err);
        }
        continue;
      }
      if (opcode === 0x0a) continue;

      if (opcode === 0x1 || opcode === 0x2) {
        if (fin) {
          fragChunks = [];
          fragBytes = 0;
          if (handlers.onMessage) handlers.onMessage(payload);
        } else {
          fragChunks = [payload];
          fragBytes = payload.length;
        }
      } else if (opcode === 0x0) {
        fragBytes += payload.length;
        if (fragBytes > MAX_WS_PAYLOAD) {
          fragChunks = [];
          fragBytes = 0;
          finishClose(new Error('WebSocket fragmented message exceeded max payload size'));
          return;
        }
        fragChunks.push(payload);
        if (fin) {
          const full = Buffer.concat(fragChunks, fragBytes);
          fragChunks = [];
          fragBytes = 0;
          if (handlers.onMessage) handlers.onMessage(full);
        }
      }
    }
  }

  sock.on('data', (chunk) => {
    if (closed) return;
    recvBuf = recvBuf.length > 0 ? Buffer.concat([recvBuf, chunk]) : Buffer.from(chunk);
    if (!upgraded) {
      const hdrEnd = recvBuf.indexOf('\r\n\r\n');
      if (hdrEnd < 0) {
        if (recvBuf.length > 16384) finishClose(new Error('WebSocket handshake header too large'));
        return;
      }
      const hdrText = recvBuf.subarray(0, hdrEnd).toString('latin1');
      recvBuf = recvBuf.subarray(hdrEnd + 4);
      const firstLine = hdrText.split('\r\n')[0] || '';
      if (!firstLine.includes(' 101 ')) {
        finishClose(new Error(`WebSocket upgrade rejected: ${firstLine}`));
        return;
      }
      const acceptMatch = /sec-websocket-accept:\s*([^\r\n]+)/i.exec(hdrText);
      if (acceptMatch && acceptMatch[1].trim() !== expectedAccept) {
        finishClose(new Error('WebSocket accept key mismatch'));
        return;
      }
      upgraded = true;
      if (handlers.onOpen) handlers.onOpen();
    }
    drainFrames();
  });

  sock.on('timeout', () => finishClose(new Error('WebSocket idle timeout')));
  sock.on('error', (err) => finishClose(err));
  sock.on('close', () => finishClose(null));

  return {
    sendBinary(buf) {
      if (closed || !upgraded || sock.destroyed) return false;
      try {
        sock.write(buildWsClientFrame(0x2, buf));
        return true;
      } catch {
        return false;
      }
    },
    close() {
      if (!closed && upgraded && !sock.destroyed) {
        try {
          sock.write(buildWsClientFrame(0x8, Buffer.alloc(0)));
        } catch {
          // Best-effort WS close frame; socket may already be closed.
        }
      }
      finishClose(null);
    },
  };
}

// Live Webcast IM Feed Manager (port of TikTok LIVE Studio 1.41.2 async/97291.67755e8f.js)
const liveIm = {
  codec: null,
  active: false,
  roomId: '',
  gen: 0,
  cursor: '',
  internalExt: '',
  fetchRule: 1,
  wsClient: null,
  wsConnected: false,
  pollTimer: null,
  hbTimer: null,
  watchdogTimer: null,
  seenIds: new Set(),
  seenOrder: [],
  failCount: 0,
  wsFailCount: 0,

  ensureCodec() {
    if (!this.codec) {
      this.codec = createWebcastImCodec();
    }
    return this.codec;
  },

  clearTimers() {
    if (this.pollTimer) {
      clearTimeout(this.pollTimer);
      this.pollTimer = null;
    }
    if (this.hbTimer) {
      clearInterval(this.hbTimer);
      this.hbTimer = null;
    }
    if (this.watchdogTimer) {
      clearTimeout(this.watchdogTimer);
      this.watchdogTimer = null;
    }
  },

  closeWsOnly() {
    if (this.hbTimer) {
      clearInterval(this.hbTimer);
      this.hbTimer = null;
    }
    if (this.watchdogTimer) {
      clearTimeout(this.watchdogTimer);
      this.watchdogTimer = null;
    }
    if (this.wsClient) {
      const c = this.wsClient;
      this.wsClient = null;
      this.wsConnected = false;
      try {
        c.close();
      } catch {
        // Best-effort IM WebSocket cleanup.
      }
    }
  },

  stop() {
    this.gen += 1;
    this.active = false;
    const prevRoom = this.roomId;
    this.roomId = '';
    this.cursor = '';
    this.internalExt = '';
    this.fetchRule = 1;
    this.clearTimers();
    this.closeWsOnly();
    this.seenIds.clear();
    this.seenOrder = [];
    if (prevRoom) {
      sendEvent('im.status', { roomId: prevRoom, state: 'disconnected', transport: 'none' });
    }
  },

  dedupAndEmit(response, transport) {
    if (!response) return;
    const codec = this.ensureCodec();
    const { events, viewerCount, totalLikes } = codec.normalizeImMessages(response.messages);
    const fresh = [];
    for (const ev of events) {
      if (ev.kind === 'hostNotice' && ev.roomId && ev.roomId !== '0' && ev.roomId !== this.roomId) continue;
      // Allow gift combo updates with the same msgId only when repeatEnd or count changed
      const dedupKey =
        ev.kind === 'gift'
          ? `gift:${ev.msgId}:${ev.count}:${ev.repeatEnd ? 1 : 0}`
          : ev.msgId
            ? `${ev.kind}:${ev.msgId}`
            : '';
      if (dedupKey) {
        if (this.seenIds.has(dedupKey)) continue;
        this.seenIds.add(dedupKey);
        this.seenOrder.push(dedupKey);
        if (this.seenOrder.length > 2000) {
          const old = this.seenOrder.shift();
          this.seenIds.delete(old);
        }
      }
      if (ev.kind === 'hostNotice') {
        // Never route private notices through chat, Alert Box or exported feed overlays.
        sendEvent('im.hostNotice', { ...ev, roomId: this.roomId });
      } else {
        fresh.push(ev);
      }
    }

    if (fresh.length > 0 || viewerCount !== null || totalLikes !== null) {
      sendEvent('im.events', {
        roomId: this.roomId,
        transport,
        events: fresh,
        viewerCount,
        totalLikes,
      });
    }
  },

  async buildCookieHeaderForUrl(urlStr) {
    try {
      const u = new URL(urlStr);
      const httpUrl = `https://${u.hostname}${u.pathname || '/'}`;
      const [hostCookies, ttCookies] = await Promise.all([
        session.defaultSession.cookies.get({ url: httpUrl }).catch(() => []),
        session.defaultSession.cookies.get({ domain: 'tiktok.com' }).catch(() => []),
      ]);
      const byName = new Map();
      for (const c of [...ttCookies, ...hostCookies]) {
        if (c && c.name) byName.set(c.name, c.value);
      }
      return Array.from(byName.entries())
        .map(([k, v]) => `${k}=${v}`)
        .join('; ');
    } catch {
      return '';
    }
  },

  async tryUpgradeWebSocket(gen, response) {
    if (!this.active || gen !== this.gen || this.wsClient || !response.pushServer) return;
    const wsUrl = buildImWebSocketUrl({
      pushServer: response.pushServer,
      routeParams: response.routeParams,
      roomId: this.roomId,
      deviceId: state.deviceId,
      cursor: this.cursor,
      internalExt: this.internalExt,
    });
    if (!wsUrl) return;

    this.fetchRule = 2;
    const cookieHdr = await this.buildCookieHeaderForUrl(wsUrl);
    if (!this.active || gen !== this.gen || this.wsClient) return;

    const ua = (session.defaultSession && session.defaultSession.getUserAgent()) || 'Mozilla/5.0';
    const codec = this.ensureCodec();
    const hbMs = Math.max(10000, Number(response.heartbeatDuration) || 10000);

    const resetWatchdog = () => {
      if (this.watchdogTimer) clearTimeout(this.watchdogTimer);
      this.watchdogTimer = setTimeout(() => {
        if (!this.active || gen !== this.gen) return;
        this.closeWsOnly();
        this.fetchRule = 1;
        sendEvent('im.status', { roomId: this.roomId, state: 'connected', transport: 'poll' });
        this.schedulePoll(gen, 250, '0');
      }, 30000);
      if (this.watchdogTimer.unref) this.watchdogTimer.unref();
    };

    this.wsClient = connectImWebSocket(
      wsUrl,
      { Cookie: cookieHdr, 'User-Agent': ua },
      {
        onOpen: () => {
          if (!this.active || gen !== this.gen) {
            this.closeWsOnly();
            return;
          }
          this.wsConnected = true;
          this.wsFailCount = 0;
          this.failCount = 0;
          this.fetchRule = 1;
          if (this.pollTimer) {
            clearTimeout(this.pollTimer);
            this.pollTimer = null;
          }
          sendEvent('im.status', { roomId: this.roomId, state: 'connected', transport: 'ws' });
          resetWatchdog();
          this.hbTimer = setInterval(() => {
            if (!this.active || gen !== this.gen || !this.wsClient) return;
            this.wsClient.sendBinary(codec.encodeHeartbeatFrame());
          }, hbMs);
          if (this.hbTimer.unref) this.hbTimer.unref();
        },
        onMessage: (buf) => {
          if (!this.active || gen !== this.gen) return;
          resetWatchdog();
          try {
            const frame = codec.decodePushFrame(buf);
            if (!frame) return;
            if (frame.payloadType === 'close') {
              this.closeWsOnly();
              this.fetchRule = 1;
              this.schedulePoll(gen, 250, '0');
              return;
            }
            if (frame.response) {
              const resp = frame.response;
              const nextCursor = (frame.headers && frame.headers.im_cursor) || resp.cursor;
              if (nextCursor) this.cursor = nextCursor;
              if (resp.internalExt) this.internalExt = resp.internalExt;
              if (resp.needAck && this.wsClient) {
                this.wsClient.sendBinary(codec.encodeAckFrame(frame.logid, resp.internalExt));
              }
              if (frame.payloadType === 'msg') {
                this.dedupAndEmit(resp, 'ws');
              }
            }
          } catch (err) {
            debugBridgeCatch('liveIm.onBinary', err);
          }
        },
        onError: () => {},
        onClose: () => {
          if (!this.active || gen !== this.gen) return;
          this.closeWsOnly();
          this.fetchRule = 1;
          sendEvent('im.status', { roomId: this.roomId, state: 'connected', transport: 'poll' });
          // Safeguard: repeated WS drops back off (1s,2s,4s... cap 30s
          // + jitter) instead of hammering reconnects.
          this.wsFailCount = (this.wsFailCount || 0) + 1;
          this.schedulePoll(gen, safeguardBackoffMs(this.wsFailCount - 1, 1000, 30000), '-1');
        },
      }
    );
  },

  schedulePoll(gen, delayMs, lastRtt) {
    if (!this.active || gen !== this.gen || this.wsConnected) return;
    if (this.pollTimer) clearTimeout(this.pollTimer);
    this.pollTimer = setTimeout(() => {
      this.pollOnce(gen, lastRtt);
    }, Math.max(100, delayMs));
    if (this.pollTimer.unref) this.pollTimer.unref();
  },

  async pollOnce(gen, lastRtt = '0') {
    if (!this.active || gen !== this.gen || this.wsConnected) return;
    const t0 = Date.now();
    const tz =
      (Intl &&
        Intl.DateTimeFormat &&
        Intl.DateTimeFormat().resolvedOptions &&
        Intl.DateTimeFormat().resolvedOptions().timeZone) ||
      'UTC';
    const locale = (typeof app.getLocale === 'function' && app.getLocale()) || 'en-US';
    const host = state.webcastBaseUrl || 'https://webcast.tiktokv.com';
    const fetchUrl = buildImFetchUrl({
      host,
      roomId: this.roomId,
      deviceId: state.deviceId,
      cursor: this.cursor,
      internalExt: this.internalExt,
      fetchRule: this.fetchRule,
      lastRtt,
      tz,
      locale,
    });

    try {
      const { bodyBuffer, status } = await ttFetchBinary(fetchUrl, {
        method: 'GET',
        headers: {
          'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8',
        },
        timeoutMs: 12000,
      });
      if (!this.active || gen !== this.gen) return;
      if (status === 200 && bodyBuffer && bodyBuffer.length > 0) {
        const resp = this.ensureCodec().decodeResponse(bodyBuffer);
        if (resp) {
          if (resp.cursor) this.cursor = resp.cursor;
          if (resp.internalExt) this.internalExt = resp.internalExt;
          if (!this.wsConnected) {
            sendEvent('im.status', { roomId: this.roomId, state: 'connected', transport: 'poll' });
          }
          this.dedupAndEmit(resp, 'poll');
          if (resp.fetchType === 1 && resp.pushServer && !this.wsClient) {
            this.tryUpgradeWebSocket(gen, resp).catch((err) =>
              debugBridgeCatch('liveIm.tryUpgradeWebSocket', err)
            );
          }
          this.failCount = 0;
          // Poll fallback only (WS push is primary and instant).
          // Anti-suspend safeguard: respect the server-suggested
          // interval, bounded to 1s..5s (<=60 requests/minute), so
          // fallback polling never looks like request spam.
          const nextDelay = Math.min(
            SAFEGUARD_POLL_MAX_MS,
            Math.max(SAFEGUARD_POLL_MIN_MS, Number(resp.fetchInterval) || SAFEGUARD_POLL_MIN_MS)
          );
          this.schedulePoll(gen, nextDelay, String(Date.now() - t0));
          return;
        }
      }
      // Safeguard: 403/429 means TikTok is rate-limiting/forbidding us —
      // pause long (exponential, cap 15min) instead of retrying blindly,
      // which is exactly what gets accounts/gifts suspended faster.
      this.failCount = (this.failCount || 0) + 1;
      if (status === 403 || status === 429) {
        sendEvent('im.status', {
          roomId: this.roomId,
          state: 'reconnecting',
          transport: 'poll',
          error: `safeguard: server ${status}, pausing outbound requests`,
        });
        this.schedulePoll(
          gen,
          safeguardBackoffMs(this.failCount - 1, SAFEGUARD_RATE_LIMIT_PAUSE_MS, 900000),
          '-1'
        );
      } else {
        this.schedulePoll(gen, safeguardBackoffMs(this.failCount - 1, 1000, 30000), '-1');
      }
    } catch (err) {
      if (!this.active || gen !== this.gen) return;
      this.failCount = (this.failCount || 0) + 1;
      sendEvent('im.status', {
        roomId: this.roomId,
        state: 'reconnecting',
        transport: 'poll',
        error: String(err && err.message ? err.message : err),
      });
      this.schedulePoll(gen, safeguardBackoffMs(this.failCount - 1, 1000, 30000), '-1');
    }
  },

  async start(roomId) {
    const rid = String(roomId || '').trim();
    if (!rid) throw new Error('roomId is required');
    if (this.active && this.roomId === rid) {
      return { ok: true, roomId: rid, alreadyRunning: true };
    }
    this.stop();
    this.active = true;
    this.roomId = rid;
    const gen = ++this.gen;
    await syncSessionCookiesAcrossDomains().catch((err) =>
      debugBridgeCatch('liveIm.start.syncCookies', err)
    );
    if (!this.active || gen !== this.gen) return { ok: false };
    sendEvent('im.status', { roomId: rid, state: 'connecting', transport: 'poll' });
    this.pollOnce(gen, '0');
    return { ok: true, roomId: rid };
  },
};


  return {
    buildWsClientFrame,
    connectImWebSocket,
    liveIm,
    safeguardBackoffMs,
    SAFEGUARD_POLL_MIN_MS,
    SAFEGUARD_RATE_LIMIT_PAUSE_MS,
  };
};
