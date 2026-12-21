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

// Chat masuk MURNI push WebSocket real-time (perintah host 2026-12-22:
// "Jangan ada polling polling pengaman juga"). Tidak ada polling chat dan
// tidak ada jeda pengaman di jalur masuk: satu fetch bootstrap di awal
// hanya untuk mengambil alamat push server + cursor, sesudah itu semua
// chat datang lewat WS dan langsung diteruskan ke Live Feed + server
// sisi. WS putus = reconnect cepat tapi stabil (250ms naik bertahap,
// cap 2s, tanpa busy-loop). Pengaman anti-suspend hanya untuk request
// KELUAR: jeda panjang bila TikTok membalas 403/429 pada bootstrap.
function safeguardBackoffMs(attempt, baseMs, capMs) {
  const grown = Math.min(capMs, baseMs * Math.pow(2, Math.min(attempt, 10)));
  return Math.round(grown + Math.random() * grown * 0.25);
}
const SAFEGUARD_RATE_LIMIT_PAUSE_MS = 120000;
const WS_RECONNECT_BASE_MS = 250;
const WS_RECONNECT_CAP_MS = 2000;
const WS_HANDSHAKE_TIMEOUT_MS = 6000;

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
  // A hung handshake must not stall chat: fail fast and reconnect.
  const handshakeTimer = setTimeout(() => {
    if (!upgraded) finishClose(new Error('WebSocket handshake timeout'));
  }, WS_HANDSHAKE_TIMEOUT_MS);
  if (handshakeTimer.unref) handshakeTimer.unref();

  function finishClose(err) {
    if (closed) return;
    closed = true;
    clearTimeout(handshakeTimer);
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
      clearTimeout(handshakeTimer);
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
  reconnectTimer: null,
  pushInfo: null,
  bootstrapInFlight: false,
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
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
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
    this.pushInfo = null;
    this.wsFailCount = 0;
    this.failCount = 0;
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

  // Reconnect WS cepat tapi stabil: 250ms, naik bertahap cap 2s.
  // Setelah 3x gagal berturut-turut, ambil alamat push server baru lewat
  // satu fetch bootstrap (bukan polling) lalu sambung WS lagi.
  scheduleReconnect(gen) {
    if (!this.active || gen !== this.gen || this.wsConnected) return;
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    this.wsFailCount = (this.wsFailCount || 0) + 1;
    const delay = Math.min(
      WS_RECONNECT_CAP_MS,
      WS_RECONNECT_BASE_MS * Math.pow(2, Math.min(this.wsFailCount - 1, 3))
    );
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      if (!this.active || gen !== this.gen || this.wsConnected || this.wsClient) return;
      if (this.wsFailCount >= 3 || !this.pushInfo) {
        this.bootstrap(gen).catch((err) => debugBridgeCatch('liveIm.bootstrap', err));
      } else {
        this.connectWs(gen).catch((err) => debugBridgeCatch('liveIm.connectWs', err));
      }
    }, delay);
    if (this.reconnectTimer.unref) this.reconnectTimer.unref();
  },

  async connectWs(gen) {
    if (!this.active || gen !== this.gen || this.wsClient || !this.pushInfo) return;
    const info = this.pushInfo;
    const wsUrl = buildImWebSocketUrl({
      pushServer: info.pushServer,
      routeParams: info.routeParams,
      roomId: this.roomId,
      deviceId: state.deviceId,
      cursor: this.cursor,
      internalExt: this.internalExt,
    });
    if (!wsUrl) {
      this.scheduleReconnect(gen);
      return;
    }
    const cookieHdr = await this.buildCookieHeaderForUrl(wsUrl);
    if (!this.active || gen !== this.gen || this.wsClient) return;
    const ua = (session.defaultSession && session.defaultSession.getUserAgent()) || 'Mozilla/5.0';
    const codec = this.ensureCodec();
    const hbMs = Math.max(10000, Number(info.heartbeatDuration) || 10000);
    // Watchdog longgar: room sepi bisa lama tanpa frame. Hanya anggap
    // mati bila sunyi jauh melebihi ritme heartbeat server.
    const watchdogMs = Math.max(60000, hbMs * 4);
    const resetWatchdog = () => {
      if (this.watchdogTimer) clearTimeout(this.watchdogTimer);
      this.watchdogTimer = setTimeout(() => {
        if (!this.active || gen !== this.gen) return;
        this.closeWsOnly();
        sendEvent('im.status', { roomId: this.roomId, state: 'reconnecting', transport: 'ws' });
        this.scheduleReconnect(gen);
      }, watchdogMs);
      if (this.watchdogTimer.unref) this.watchdogTimer.unref();
    };
    let opened = false;
    this.wsClient = connectImWebSocket(
      wsUrl,
      { Cookie: cookieHdr, 'User-Agent': ua },
      {
        onOpen: () => {
          if (!this.active || gen !== this.gen) {
            this.closeWsOnly();
            return;
          }
          opened = true;
          this.wsConnected = true;
          this.wsFailCount = 0;
          this.failCount = 0;
          sendEvent('im.status', { roomId: this.roomId, state: 'connected', transport: 'ws' });
          resetWatchdog();
          if (this.hbTimer) clearInterval(this.hbTimer);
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
              this.scheduleReconnect(gen);
              return;
            }
            if (frame.response) {
              const resp = frame.response;
              const nextCursor = (frame.headers && frame.headers.im_cursor) || resp.cursor;
              if (nextCursor) this.cursor = nextCursor;
              if (resp.internalExt) this.internalExt = resp.internalExt;
              if (resp.pushServer) {
                this.pushInfo = {
                  pushServer: resp.pushServer,
                  routeParams: resp.routeParams || {},
                  heartbeatDuration: resp.heartbeatDuration,
                };
              }
              if (resp.needAck && this.wsClient) {
                this.wsClient.sendBinary(codec.encodeAckFrame(frame.logid, resp.internalExt));
              }
              if (frame.payloadType === 'msg') {
                // Push murni: langsung emit, tanpa debounce/batch/jeda.
                this.dedupAndEmit(resp, 'ws');
              }
            }
          } catch (err) {
            // Frame aneh tidak boleh menjatuhkan koneksi chat.
            debugBridgeCatch('liveIm.onBinary', err);
          }
        },
        onError: (err) => {
          debugBridgeCatch('liveIm.wsError', err);
        },
        onClose: () => {
          if (!this.active || gen !== this.gen) return;
          const wasOpen = opened;
          this.closeWsOnly();
          sendEvent('im.status', { roomId: this.roomId, state: 'reconnecting', transport: 'ws' });
          if (wasOpen) this.wsFailCount = 0;
          this.scheduleReconnect(gen);
        },
      }
    );
  },

  // Satu fetch bootstrap: ambil alamat push server + cursor + event awal,
  // lalu serahkan semuanya ke WebSocket push. Ini BUKAN polling — tidak
  // ada fetch berkala; fetch hanya diulang bila WS gagal 3x berturut-turut
  // (alamat push mungkin basi) atau server belum memberi pushServer.
  async bootstrap(gen) {
    if (!this.active || gen !== this.gen || this.wsConnected || this.bootstrapInFlight) return;
    this.bootstrapInFlight = true;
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
      fetchRule: 1,
      lastRtt: '0',
      tz,
      locale,
    });
    try {
      const { bodyBuffer, status } = await ttFetchBinary(fetchUrl, {
        method: 'GET',
        headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
        timeoutMs: 12000,
      });
      if (!this.active || gen !== this.gen) return;
      if (status === 200 && bodyBuffer && bodyBuffer.length > 0) {
        const resp = this.ensureCodec().decodeResponse(bodyBuffer);
        if (resp) {
          if (resp.cursor) this.cursor = resp.cursor;
          if (resp.internalExt) this.internalExt = resp.internalExt;
          this.dedupAndEmit(resp, 'ws');
          this.failCount = 0;
          if (resp.pushServer) {
            this.pushInfo = {
              pushServer: resp.pushServer,
              routeParams: resp.routeParams || {},
              heartbeatDuration: resp.heartbeatDuration,
            };
            this.wsFailCount = 0;
            await this.connectWs(gen);
            return;
          }
          // Server belum memberi alamat push: coba bootstrap lagi sebentar
          // lagi (bukan polling chat — belum ada jalur push untuk disambung).
          this.scheduleReconnect(gen);
          return;
        }
      }
      this.failCount = (this.failCount || 0) + 1;
      if (status === 403 || status === 429) {
        // Pengaman aksi KELUAR saja: TikTok membatasi request kita, jeda
        // panjang sebelum bootstrap berikutnya. Chat masuk tidak disentuh
        // karena memang belum ada koneksi push yang bisa diperlambat.
        sendEvent('im.status', {
          roomId: this.roomId,
          state: 'reconnecting',
          transport: 'ws',
          error: `safeguard: server ${status}, pausing outbound requests`,
        });
        if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
        this.reconnectTimer = setTimeout(() => {
          this.reconnectTimer = null;
          this.bootstrap(gen).catch((err) => debugBridgeCatch('liveIm.bootstrap', err));
        }, safeguardBackoffMs(this.failCount - 1, SAFEGUARD_RATE_LIMIT_PAUSE_MS, 900000));
        if (this.reconnectTimer.unref) this.reconnectTimer.unref();
      } else {
        this.scheduleReconnect(gen);
      }
    } catch (err) {
      if (!this.active || gen !== this.gen) return;
      this.failCount = (this.failCount || 0) + 1;
      sendEvent('im.status', {
        roomId: this.roomId,
        state: 'reconnecting',
        transport: 'ws',
        error: String(err && err.message ? err.message : err),
      });
      this.scheduleReconnect(gen);
    } finally {
      this.bootstrapInFlight = false;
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
    sendEvent('im.status', { roomId: rid, state: 'connecting', transport: 'ws' });
    this.bootstrap(gen).catch((err) => debugBridgeCatch('liveIm.bootstrap', err));
    return { ok: true, roomId: rid };
  },
};


  return {
    buildWsClientFrame,
    connectImWebSocket,
    liveIm,
    safeguardBackoffMs,
    WS_RECONNECT_BASE_MS,
    WS_RECONNECT_CAP_MS,
    SAFEGUARD_RATE_LIMIT_PAUSE_MS,
  };
};
