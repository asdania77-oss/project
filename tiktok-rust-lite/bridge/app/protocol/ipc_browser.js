'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');
const protobuf = require('protobufjs');
const { PROTO_TO_OBJECT_OPTS } = require('./stream_audio.js');
const { layerColorKeySpec, layerChromaKeySpec } = require('./scene_visual.js');

function createProtoCodec(protoJsonPath) {
  const raw = JSON.parse(fs.readFileSync(protoJsonPath, 'utf8'));
  const root = protobuf.Root.fromJSON(raw);

  const BaseRequest = root.lookupType('ls_base.Request');
  const BaseEvent = root.lookupType('ls_base.Event');

  function lookupMethodType(methodName, suffix) {
    return root.lookupType(`${methodName}.${suffix}`);
  }

  function encodeRpcCall(methodName, callId, paramsObj) {
    const ReqType = lookupMethodType(methodName, 'Request');
    const err = ReqType.verify(paramsObj || {});
    // Note: protobufjs verify can be strict on enum names vs numbers; create() handles coerced fields matching main-bundle.js
    void err;
    const reqMsg = ReqType.create(paramsObj || {});
    const serializedData = Buffer.from(ReqType.encode(reqMsg).finish());

    const headerMsg = BaseRequest.create({
      timestamp: Date.now(),
      callid: String(callId),
      version: 0,
      name: String(methodName),
      debugInfo: {
        printArgs: false,
        printCost: false,
        printDbgview: false,
        printLog: false,
        jsonBody: false,
      },
    });
    const requestHeader = Buffer.from(BaseRequest.encode(headerMsg).finish());
    return { requestHeader, serializedData };
  }

  function decodeResponsePayload(methodName, payloadBuf) {
    try {
      const RespType = lookupMethodType(methodName, 'Response');
      const decoded = RespType.decode(Buffer.from(payloadBuf));
      return RespType.toObject(decoded, PROTO_TO_OBJECT_OPTS);
    } catch {
      // Methods without a nested Response message return empty ack
      return {};
    }
  }

  function decodeBaseEvent(eventHeaderBuf) {
    const decoded = BaseEvent.decode(Buffer.from(eventHeaderBuf));
    return BaseEvent.toObject(decoded, PROTO_TO_OBJECT_OPTS);
  }

  function decodeEventPayload(eventName, payloadBuf) {
    if (!eventName || !payloadBuf || payloadBuf.length === 0) {
      return {};
    }
    try {
      const EvtType = root.lookupType(eventName);
      const decoded = EvtType.decode(Buffer.from(payloadBuf));
      return EvtType.toObject(decoded, PROTO_TO_OBJECT_OPTS);
    } catch {
      return {};
    }
  }

  return {
    root,
    encodeRpcCall,
    decodeResponsePayload,
    decodeBaseEvent,
    decodeEventPayload,
  };
}

async function dispatchRpcLine(rawLine, handlers) {
  let msg;
  try {
    msg = JSON.parse(rawLine);
  } catch (err) {
    return JSON.stringify({
      id: null,
      ok: false,
      result: null,
      error: `Invalid JSON: ${err instanceof Error ? err.message : String(err)}`,
    });
  }

  const id = msg && Object.prototype.hasOwnProperty.call(msg, 'id') ? msg.id : null;
  const method = msg && typeof msg.method === 'string' ? msg.method : '';
  const params = msg && typeof msg.params === 'object' && msg.params !== null ? msg.params : {};

  const fn = handlers[method];
  if (typeof fn !== 'function') {
    return JSON.stringify({
      id,
      ok: false,
      result: null,
      error: `Unknown RPC method: ${method}`,
    });
  }

  try {
    const result = await fn(params);
    return JSON.stringify({
      id,
      ok: true,
      result: result === undefined ? null : result,
      error: null,
    });
  } catch (err) {
    return JSON.stringify({
      id,
      ok: false,
      result: null,
      error: err instanceof Error ? err.message : String(err),
    });
  }
}

/**
 * Detects channels following Windows Default audio (`usesDefault === true`) whose live
 * system default device ID has changed (e.g., plugging in headphones/USB mic or switching
 * Windows default playback/recording device).
 */

function verifyPipeHelloLine(line, expectedSecret) {
  if (typeof line !== 'string' || typeof expectedSecret !== 'string' || !expectedSecret) {
    return false;
  }
  let parsed;
  try {
    parsed = JSON.parse(line);
  } catch {
    return false;
  }
  if (!parsed || typeof parsed !== 'object' || typeof parsed.hello !== 'string') {
    return false;
  }
  const actualBuf = Buffer.from(parsed.hello, 'utf8');
  const expectedBuf = Buffer.from(expectedSecret, 'utf8');
  if (actualBuf.length !== expectedBuf.length) {
    return false;
  }
  return crypto.timingSafeEqual(actualBuf, expectedBuf);
}

function createAuthenticatedPipeServers({
  reqPipe,
  resPipe,
  secret,
  handshakeTimeoutMs = 5000,
  onBothReady = () => {},
  onRpcLine = () => {},
  onReqDisconnect = () => {},
} = {}) {
  let resAuthedSocket = null;
  let reqAuthedSocket = null;
  let bothReady = false;
  const pendingRpcLines = [];

  const maybeActivate = () => {
    if (bothReady || !resAuthedSocket || !reqAuthedSocket) {
      return;
    }
    bothReady = true;
    onBothReady(resAuthedSocket);
    while (pendingRpcLines.length > 0) {
      const queued = pendingRpcLines.shift();
      onRpcLine(queued);
    }
  };

  const resServer = net.createServer((sock) => {
    if (resAuthedSocket) {
      sock.destroy();
      return;
    }
    let buf = '';
    let authed = false;
    sock.setEncoding('utf8');
    const timer = setTimeout(() => {
      if (!authed && !sock.destroyed) {
        sock.destroy();
      }
    }, handshakeTimeoutMs);
    if (typeof timer.unref === 'function') {
      timer.unref();
    }

    sock.on('data', (chunk) => {
      if (authed) return;
      buf += chunk;
      const nl = buf.indexOf('\n');
      if (nl < 0) {
        if (buf.length > 4096) {
          clearTimeout(timer);
          sock.destroy();
        }
        return;
      }
      clearTimeout(timer);
      const helloLine = buf.slice(0, nl).trim();
      buf = '';
      if (resAuthedSocket || !verifyPipeHelloLine(helloLine, secret)) {
        sock.destroy();
        return;
      }
      authed = true;
      resAuthedSocket = sock;
      resServer.close();
      maybeActivate();
    });

    sock.on('close', () => {
      clearTimeout(timer);
    });
    sock.on('error', () => {
      clearTimeout(timer);
    });
  });

  const reqServer = net.createServer((sock) => {
    if (reqAuthedSocket) {
      sock.destroy();
      return;
    }
    let buf = '';
    let authed = false;
    sock.setEncoding('utf8');
    const timer = setTimeout(() => {
      if (!authed && !sock.destroyed) {
        sock.destroy();
      }
    }, handshakeTimeoutMs);
    if (typeof timer.unref === 'function') {
      timer.unref();
    }

    sock.on('data', (chunk) => {
      buf += chunk;
      if (!authed && buf.indexOf('\n') < 0 && buf.length > 4096) {
        clearTimeout(timer);
        sock.destroy();
        return;
      }
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).trim();
        buf = buf.slice(nl + 1);
        if (!authed) {
          clearTimeout(timer);
          if (reqAuthedSocket || !verifyPipeHelloLine(line, secret)) {
            sock.destroy();
            return;
          }
          authed = true;
          reqAuthedSocket = sock;
          reqServer.close();
          maybeActivate();
          continue;
        }
        if (!line) continue;
        if (bothReady) {
          onRpcLine(line);
        } else {
          pendingRpcLines.push(line);
        }
      }
    });

    sock.on('close', () => {
      clearTimeout(timer);
      if (authed && sock === reqAuthedSocket) {
        onReqDisconnect();
      }
    });
    sock.on('error', () => {
      clearTimeout(timer);
      if (authed && sock === reqAuthedSocket) {
        onReqDisconnect();
      }
    });
  });

  resServer.listen(resPipe);
  reqServer.listen(reqPipe);

  return {
    resServer,
    reqServer,
    getResSocket: () => resAuthedSocket,
    getReqSocket: () => reqAuthedSocket,
    isBothReady: () => bothReady,
    closeAll: () => {
      try {
        resServer.close();
      } catch {}
      try {
        reqServer.close();
      } catch {}
      if (resAuthedSocket && !resAuthedSocket.destroyed) {
        resAuthedSocket.destroy();
      }
      if (reqAuthedSocket && !reqAuthedSocket.destroyed) {
        reqAuthedSocket.destroy();
      }
    },
  };
}

const DEFAULT_TIKTOK_APPEAL_URL = 'https://livecenter.tiktok.com/';

function validateTikTokAppealUrl(raw) {
  const s = String(raw === undefined || raw === null ? '' : raw).trim();
  if (!s) return null;
  try {
    const u = new URL(s);
    if (u.protocol !== 'https:') {
      return null;
    }
    if (u.username || u.password) {
      return null;
    }
    const host = u.hostname.toLowerCase().replace(/\.$/, '');
    if (host !== 'tiktok.com' && !host.endsWith('.tiktok.com')) {
      return null;
    }
    return u.toString();
  } catch {
    return null;
  }
}

function resolveTikTokAppealUrl(raw) {
  return validateTikTokAppealUrl(raw) || DEFAULT_TIKTOK_APPEAL_URL;
}

function validateBrowserSourceUrl(raw) {
  const s = String(raw || '').trim();
  if (!s) return null;
  try {
    const u = new URL(s);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') {
      return null;
    }
    return u.toString();
  } catch {
    return null;
  }
}

function isAllowedBrowserNavigationUrl(raw) {
  return validateBrowserSourceUrl(raw) !== null;
}

// Strips query strings, fragments, and embedded credentials from URLs before logging so overlay
// tokens (e.g. Saweria streamKey, SociaBuzz params) never leak to debug logs or events.
function redactUrl(raw) {
  const s = String(raw === undefined || raw === null ? '' : raw).trim();
  if (!s) return '';
  try {
    const u = new URL(s);
    if (u.protocol === 'http:' || u.protocol === 'https:') {
      return `${u.origin}${u.pathname}`;
    }
    return `${u.protocol}[redacted]`;
  } catch {
    return '[invalid-url]';
  }
}

function redactInlineUrls(text) {
  return String(text === undefined || text === null ? '' : text).replace(
    /https?:\/\/[^\s"'<>)\]]+/gi,
    (match) => redactUrl(match)
  );
}

// Must stay in lockstep with `sanitize_browser_layer_id` in
// `crates/studio-app/src/obs_model/scene.rs` (tested with identical vectors on both sides).
function sanitizeBrowserLayerId(clientId) {
  const cleaned = String(clientId === undefined || clientId === null ? '' : clientId)
    .replace(/[^A-Za-z0-9_-]/gu, '_')
    .slice(0, 48);
  return cleaned || 'browser';
}

function clampBrowserSourceDimensions(rawWidth, rawHeight) {
  const width = Math.max(16, Math.min(1920, Math.round(Number(rawWidth) || 800)));
  const height = Math.max(16, Math.min(1920, Math.round(Number(rawHeight) || 600)));
  return { width, height };
}

function escapeRegExp(str) {
  return String(str).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

// Removes Electron and app-name tokens from the real session User-Agent so the
// genuine Chromium version is preserved instead of spoofing a hardcoded Chrome version.
function sanitizeBrowserUserAgent(rawUa, appName = '') {
  let ua = String(rawUa || '').trim();
  if (!ua) return '';
  ua = ua.replace(/\s*Electron\/\S+/gi, '');
  ua = ua.replace(/\s*TikTok(?:\s*LIVE\s*Studio(?:\s*Lite)?)?\/\S+/gi, '');
  const trimmedApp = String(appName || '').trim();
  if (trimmedApp) {
    const compactApp = trimmedApp.replace(/\s+/g, '');
    for (const token of new Set([trimmedApp, compactApp])) {
      if (!token) continue;
      const re = new RegExp(`\\s*${escapeRegExp(token)}\\/\\S+`, 'gi');
      ua = ua.replace(re, '');
    }
  }
  return ua.replace(/\s{2,}/g, ' ').trim();
}

// Detects solid opaque white BGRA frames produced during initial Chromium offscreen navigation
// before transparent background styles take effect, so they never flash white on stream/preview.
function isSolidOpaqueWhiteBgra(bgra, width, height) {
  if (!bgra || width <= 0 || height <= 0 || bgra.length < width * height * 4) {
    return false;
  }
  const stepX = Math.max(1, Math.floor(width / 24));
  const stepY = Math.max(1, Math.floor(height / 24));
  let sampled = 0;
  let whiteCount = 0;
  for (let y = 0; y < height; y += stepY) {
    const rowOff = y * width * 4;
    for (let x = 0; x < width; x += stepX) {
      const idx = rowOff + x * 4;
      sampled += 1;
      if (bgra[idx] >= 250 && bgra[idx + 1] >= 250 && bgra[idx + 2] >= 250 && bgra[idx + 3] >= 250) {
        whiteCount += 1;
      }
    }
  }
  return sampled > 0 && whiteCount / sampled >= 0.98;
}

const IMAGE_BACKED_LAYER_KINDS = Object.freeze(
  new Set([
    'image',
    'text',
    'color',
    'slideshow',
    'alert_box',
    'viewer_wishes',
    'stream_alert',
  ])
);

function isImageBackedLayerKind(kind) {
  return IMAGE_BACKED_LAYER_KINDS.has(String(kind || '').trim().toLowerCase());
}

function buildSceneLayerSignature(layer) {
  const normKind = String((layer && layer.kind) || 'monitor').trim().toLowerCase();
  const payload = layer && layer.payload && typeof layer.payload === 'object' ? layer.payload : null;
  const animatedText = Boolean(layer && layer.animatedText === true);
  const restartOnActive = Boolean(
    layer &&
      (layer.mediaRestartOnActive === true ||
        (payload && (payload.restartOnActive === true || payload.mediaRestartOnActive === true)))
  );
  return JSON.stringify({
    kind: normKind,
    sourceKey: (layer && layer.sourceKey) || '',
    imagePath: (layer && layer.imagePath) || '',
    assetRev: IMAGE_BACKED_LAYER_KINDS.has(normKind) ||
      (normKind === 'media' && layer && layer.animatedText === true)
      ? `ar:${payload && payload.assetRev !== undefined && payload.assetRev !== null ? String(payload.assetRev) : ''}`
      : undefined,
    mediaPath: (layer && layer.mediaPath) || '',
    // Animated text always loops muted in software decode (see
    // buildFavCreateParam); normalize here too so unrelated media
    // settings on the layer never recreate (restart) the animation.
    mediaLoop: animatedText ? true : !layer || layer.mediaLoop !== false,
    mediaHardDecode: animatedText ? false : !layer || layer.mediaHardDecode !== false,
    mediaRestartOnActive: animatedText ? false : restartOnActive,
    mediaAudio:
      normKind === 'media' && !animatedText
        ? [layer.mediaVolume ?? 1, Boolean(layer.mediaMuted), Number(payload?.monitorType) || 1]
        : undefined,
    showCursor: !layer || layer.showCursor !== false,
    forceWinrt: !layer || layer.forceWinrt !== false,
    forbidGameInject: Boolean(layer && layer.forbidGameInject),
    browserUrl:
      normKind === 'browser' ? String((payload && payload.url) || (layer && layer.sourceKey) || '') : '',
    browserMuted: normKind === 'browser' ? Boolean(payload && payload.muted) : false,
    browserCss: normKind === 'browser' ? String((payload && payload.customCss) || '') : '',
    cameraMode: normKind === 'camera'
      ? [Number(layer.sourceWidth) || 1280, Number(layer.sourceHeight) || 720, Number(layer.cameraFps) || 30,
         // background-blur amount: toggling it must recreate the camera visual
         (Array.isArray(layer.filters)
           ? layer.filters.filter((f) => f && f.kind === 'background_blur' && f.enabled !== false)
               .map((f) => Number(f.blurAmount) || 18)
           : [])]
      : undefined,
    mobileCast:
      normKind === 'mobile_cast'
        ? [
            Number(payload?.protocol ?? 1),
            String(payload?.castName || ''),
            Boolean(payload?.openMic),
            Number(payload?.micScale ?? 0),
            Number(payload?.reconnectNonce || 0),
          ]
        : undefined,
    browserDims:
      normKind === 'browser'
        ? `${Number(layer && layer.sourceWidth) || 800}x${Number(layer && layer.sourceHeight) || 600}@${Number(layer && layer.cameraFps) || 'canvas'}`
        : '',
    // Achromatic color key changes the rendering route (Chromium WebGL
    // keying page / browser paint path instead of ls_fav/ls_image/
    // ls_camera/native browser capture), so toggling it must recreate
    // the visual. Only presence is signed: key color / similarity /
    // smoothness slider changes are pushed live as uniforms/spec.
    colorKey: (['window','game','monitor'].includes(normKind) ? layerChromaKeySpec(layer) : layerColorKeySpec(layer)) ? 1 : 0,
  });
}

const IPC_CACHE_TAG_IV = Object.freeze([
  0x26b303c0,
  0xdcf44ba3,
  0xfeee005c,
  0x6ce50f32,
  0xe6f94ecb,
  0x7ae12b10,
  0x872ab5c9,
  0xe773fabf,
]);

function computeIpcCacheTag(input) {
  const data = Buffer.isBuffer(input)
    ? input
    : Buffer.from(String(input === undefined || input === null ? '' : input), 'utf8');
  const s = Uint32Array.from(IPC_CACHE_TAG_IV);
  for (let i = 0; i < data.length; i += 1) {
    const lane = i & 7;
    const mixed = (Math.imul(s[lane] ^ data[i], 0x9e3779b1) + s[(lane + 3) & 7] + i) | 0;
    s[lane] = ((mixed << 13) | (mixed >>> 19)) >>> 0;
  }
  for (let round = 0; round < 8; round += 1) {
    const prev = s[(round + 7) & 7];
    const cur = (Math.imul(s[round] ^ (prev >>> 11), 0x85ebca6b) + data.length + round) | 0;
    s[round] = (cur ^ (cur >>> 16)) >>> 0;
  }
  const hi = (s[0] ^ s[2] ^ s[4] ^ s[6]) >>> 0;
  const lo = (s[1] ^ s[3] ^ s[5] ^ s[7]) >>> 0;
  return `${hi.toString(16).padStart(8, '0')}${lo.toString(16).padStart(8, '0')}`;
}

const BROWSER_FRAME_ARTIFACT_SUFFIXES = Object.freeze([
  '_0.png',
  '_1.png',
  '_latest.png',
  '_latest.png.tmp',
  '_debug.log',
]);

const MANAGED_BROWSER_FRAME_FILE_RE =
  /^browser_[A-Za-z0-9_-]{1,48}_(?:0\.png|1\.png|latest\.png|latest\.png\.tmp|debug\.log)$/;

const BROWSER_FRAME_STALE_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;

function browserFrameArtifactFilenames(clientId) {
  const safeId = sanitizeBrowserLayerId(clientId);
  return BROWSER_FRAME_ARTIFACT_SUFFIXES.map((suffix) => `browser_${safeId}${suffix}`);
}

function isManagedBrowserFrameFile(filename) {
  return typeof filename === 'string' && MANAGED_BROWSER_FRAME_FILE_RE.test(filename);
}

function deleteBrowserFrameFiles(frameDir, clientId, onError) {
  if (!frameDir) return [];
  const removed = [];
  for (const name of browserFrameArtifactFilenames(clientId)) {
    const fullPath = path.join(frameDir, name);
    try {
      fs.unlinkSync(fullPath);
      removed.push(name);
    } catch (err) {
      if (err && err.code === 'ENOENT') continue;
      if (typeof onError === 'function') {
        onError(name, err);
      }
    }
  }
  return removed;
}

function cleanupStaleBrowserFrameFiles(
  frameDir,
  nowMs = Date.now(),
  maxAgeMs = BROWSER_FRAME_STALE_MAX_AGE_MS,
  onError
) {
  const deleted = [];
  const kept = [];
  if (!frameDir || !fs.existsSync(frameDir)) {
    return { deleted, kept };
  }
  let entries;
  try {
    entries = fs.readdirSync(frameDir, { withFileTypes: true });
  } catch (err) {
    if (typeof onError === 'function') onError(frameDir, err);
    return { deleted, kept };
  }
  const cutoff = nowMs - Math.max(0, Number(maxAgeMs) || 0);
  for (const entry of entries) {
    // Only consider direct regular files inside browser_frames; never touch directories or symlinks.
    if (!entry.isFile()) continue;
    if (!isManagedBrowserFrameFile(entry.name)) {
      kept.push(entry.name);
      continue;
    }
    const fullPath = path.join(frameDir, entry.name);
    try {
      const st = fs.lstatSync(fullPath);
      if (!st.isFile()) continue;
      if (st.mtimeMs < cutoff) {
        fs.unlinkSync(fullPath);
        deleted.push(entry.name);
      } else {
        kept.push(entry.name);
      }
    } catch (err) {
      if (err && err.code === 'ENOENT') continue;
      if (typeof onError === 'function') onError(entry.name, err);
    }
  }
  return { deleted, kept };
}

const CONSOLE_MESSAGE_LEVELS = Object.freeze({
  0: 'verbose',
  1: 'info',
  2: 'warn',
  3: 'error',
});

// Supports both legacy Electron `console-message` signature (event, level, message, line, sourceId)
// and newer Electron object signature (eventWithLevelAndMessage).
function normalizeConsoleMessageArgs(event, level, message, line, sourceId) {
  let rawLevel = level;
  let rawMessage = message;
  let rawLine = line;
  let rawSourceId = sourceId;

  if (
    rawMessage === undefined &&
    event &&
    typeof event === 'object' &&
    ('message' in event || 'level' in event)
  ) {
    rawLevel = event.level;
    rawMessage = event.message;
    rawLine = event.lineNumber !== undefined ? event.lineNumber : event.line;
    rawSourceId = event.sourceId;
  }

  let levelName;
  if (typeof rawLevel === 'number' && Number.isFinite(rawLevel)) {
    levelName = CONSOLE_MESSAGE_LEVELS[rawLevel] || String(rawLevel);
  } else {
    const s = String(rawLevel === undefined || rawLevel === null ? 'info' : rawLevel)
      .trim()
      .toLowerCase();
    levelName = s === 'warning' ? 'warn' : s || 'info';
  }

  const parsedLine = Number(rawLine);
  return {
    level: levelName,
    message: String(rawMessage === undefined || rawMessage === null ? '' : rawMessage),
    line: Number.isFinite(parsedLine) && parsedLine >= 0 ? Math.trunc(parsedLine) : 0,
    sourceId: String(rawSourceId === undefined || rawSourceId === null ? '' : rawSourceId),
  };
}

const BROWSER_DEBUG_LOG_MAX_BYTES = 1024 * 1024;
const BROWSER_DEBUG_LOG_KEEP_BYTES = 256 * 1024;
const BROWSER_DEBUG_LOG_TRUNCATED_HEADER = Buffer.from('[log truncated]\n', 'utf8');

function truncateDebugLogBuffer(
  buf,
  maxBytes = BROWSER_DEBUG_LOG_MAX_BYTES,
  keepBytes = BROWSER_DEBUG_LOG_KEEP_BYTES
) {
  const input = Buffer.isBuffer(buf) ? buf : Buffer.from(String(buf || ''), 'utf8');
  if (input.length <= maxBytes) {
    return null;
  }
  const safeKeep = Math.max(0, Math.min(keepBytes, maxBytes - BROWSER_DEBUG_LOG_TRUNCATED_HEADER.length));
  let tail = safeKeep > 0 ? input.subarray(Math.max(0, input.length - safeKeep)) : Buffer.alloc(0);
  const firstNl = tail.indexOf(0x0a);
  if (firstNl >= 0 && firstNl + 1 < tail.length) {
    tail = tail.subarray(firstNl + 1);
  }
  return Buffer.concat([BROWSER_DEBUG_LOG_TRUNCATED_HEADER, tail]);
}

function buildBrowserVisibilityOverrideScript() {
  return `(() => {
    try {
      const before = typeof document !== 'undefined' ? String(document.visibilityState) : 'unknown';
      const defineVisible = (target) => {
        if (!target) return;
        try {
          Object.defineProperty(target, 'visibilityState', {
            configurable: true,
            get: () => 'visible',
          });
        } catch {}
        try {
          Object.defineProperty(target, 'hidden', {
            configurable: true,
            get: () => false,
          });
        } catch {}
        try {
          Object.defineProperty(target, 'webkitVisibilityState', {
            configurable: true,
            get: () => 'visible',
          });
        } catch {}
        try {
          Object.defineProperty(target, 'webkitHidden', {
            configurable: true,
            get: () => false,
          });
        } catch {}
        try {
          Object.defineProperty(target, 'hasFocus', {
            configurable: true,
            value: () => true,
          });
        } catch {}
      };
      defineVisible(typeof Document !== 'undefined' ? Document.prototype : null);
      defineVisible(typeof document !== 'undefined' ? document : null);
      if (typeof document !== 'undefined' && typeof Event === 'function') {
        try {
          document.dispatchEvent(new Event('visibilitychange'));
        } catch {}
      }
      return {
        before,
        after: typeof document !== 'undefined' ? String(document.visibilityState) : 'unknown',
        hidden: typeof document !== 'undefined' ? Boolean(document.hidden) : null,
        hasFocus:
          typeof document !== 'undefined' && typeof document.hasFocus === 'function'
            ? Boolean(document.hasFocus())
            : null,
      };
    } catch (e) {
      return { before: 'error', after: 'error', hidden: null, hasFocus: null, error: String(e) };
    }
  })();`;
}

const ST_SURFACE_RETRY_COOLDOWN_MS = 60 * 1000;

// Skips repeated headless STService texture-creation stalls for the same (previewId, size)
// after a recent timeout so adding/editing Browser Sources never blocks for seconds.
function shouldSkipStSurfaceRetry(
  failedKey,
  failedAt,
  targetKey,
  nowMs = Date.now(),
  cooldownMs = ST_SURFACE_RETRY_COOLDOWN_MS
) {
  if (!failedKey || !targetKey || failedKey !== targetKey) {
    return false;
  }
  const at = Number(failedAt) || 0;
  if (at <= 0) return false;
  const elapsed = Number(nowMs) - at;
  return elapsed >= 0 && elapsed < Math.max(0, Number(cooldownMs) || 0);
}

// OBS / studio-app stores scene layers bottom-to-top (`layers[len-1]` is the top row in Sources
// and renders on top). MediaSDK `ls_layout.ResetOrder` expects front-to-back (`visualIds[0]`
// renders on top), so we reverse before sending.

// MS_API_Initialize accepts only one startup dispatch per server. Keep the same promise
// until preview setup finishes, including the interval after the native reply arrives.
function createMediaSdkInitializer(start) {
  let pending;
  return (params) => {
    if (!pending) {
      pending = start(params).finally(() => { pending = undefined; });
    }
    return pending;
  };
}

const ALERT_CARD_DEFAULT_WIDTH = 760;
const ALERT_CARD_DEFAULT_HEIGHT = 148;
const ALERT_CARD_IDLE_TIMEOUT_MS = 30000;
const ALERT_CARD_FONT_SETTLE_TIMEOUT_MS = 600;
const ALLOWED_ALERT_CARD_KINDS = Object.freeze(new Set(['follow', 'gift', 'share', 'like']));

function clampAlertCardDimensions(rawWidth, rawHeight) {
  const parsedW = Number(rawWidth);
  const parsedH = Number(rawHeight);
  const baseW =
    Number.isFinite(parsedW) && parsedW !== 0 ? Math.round(parsedW) : ALERT_CARD_DEFAULT_WIDTH;
  const baseH =
    Number.isFinite(parsedH) && parsedH !== 0 ? Math.round(parsedH) : ALERT_CARD_DEFAULT_HEIGHT;
  return {
    width: Math.max(64, Math.min(1920, baseW)),
    height: Math.max(32, Math.min(1080, baseH)),
  };
}

function validateAlertCardOutPath(rawOutPath) {
  const trimmed = String(rawOutPath === undefined || rawOutPath === null ? '' : rawOutPath).trim();
  if (!trimmed || trimmed.includes('\0') || !/\.png$/i.test(trimmed)) {
    throw new Error('renderAlertCard requires a non-empty .png outPath');
  }
  const base = path.basename(trimmed);
  if (!base || base.length <= 4) {
    throw new Error('renderAlertCard requires a non-empty .png filename');
  }
  return trimmed;
}

function escapeAlertHtml(raw) {
  return String(raw === undefined || raw === null ? '' : raw)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function sanitizeAlertCustomCss(rawCss) {
  let css = String(rawCss === undefined || rawCss === null ? '' : rawCss).replace(/\0/g, '');
  while (/<\/style/i.test(css)) {
    css = css.replace(/<\/style/gi, '');
  }
  // Treat CSS as untrusted. Strip imports (including quoted URLs with
  // semicolons), and neutralize non-inline image/font sources. CSP on this
  // data document also covers CSS escapes, variables and future URL syntax.
  // Normalize escapes in identifiers, leaving quoted strings and data alone.
  css = css.replace(/"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|\/\*[\s\S]*?\*\/|\\([0-9a-f]{1,6})[ \t\r\n\f]?|\\([a-z-])/gi,
    (token, hex, letter) => {
      if (token.startsWith('/*')) return '';
      if (letter) return letter;
      if (!hex) return token;
      const code = parseInt(hex, 16);
      return (code >= 65 && code <= 90) || (code >= 97 && code <= 122) ? String.fromCharCode(code) : token;
    });
  const tokens = /"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|@import\b|(?:-webkit-)?image-set\s*\(|\burl\s*\(|[();]/gi;
  let out = '';
  let from = 0;
  let dropping = false;
  let depth = 0;
  let imageDepth = -1;
  for (const token of css.matchAll(tokens)) {
    const part = token[0];
    const at = token.index;
    if (at < from) continue;
    if (dropping) {
      if (part === ';' && depth === 0) {
        from = at + 1;
        dropping = false;
      } else if (part.endsWith('(')) depth++;
      else if (part === ')') depth = Math.max(0, depth - 1);
      continue;
    }
    if (part.startsWith('@')) {
      out += css.slice(from, at);
      dropping = true;
      depth = 0;
      continue;
    }
    if (part.endsWith('(')) {
      depth++;
      if (/image-set/i.test(part)) imageDepth = depth;
      if (/^url/i.test(part) && !/^\s*["']?data:/i.test(css.slice(at + part.length))) {
        out += css.slice(from, at) + 'url("data:,")';
        const close = css.indexOf(')', at + part.length);
        if (close < 0) return out;
        from = close + 1;
        depth--;
      }
    } else if (part === ')') {
      if (depth === imageDepth) imageDepth = -1;
      depth = Math.max(0, depth - 1);
    } else if (depth === imageDepth && /^["']/.test(part) && !/^["']data:/i.test(part)) {
      out += css.slice(from, at) + '"data:,"';
      from = at + part.length;
    }
  }
  // Removing comments/imports may join two fragments of a closing tag.
  return (dropping ? out : out + css.slice(from)).replace(/<\/style/gi, '<\\/style');
}

function sanitizeAlertImageDataUrl(rawDataUrl) {
  const compact = String(rawDataUrl === undefined || rawDataUrl === null ? '' : rawDataUrl)
    .replace(/\s+/g, '')
    .trim();
  if (!compact) return '';
  if (!/^data:image\/[a-z0-9.+-]+;base64,[A-Za-z0-9+/=_-]+$/i.test(compact)) {
    return '';
  }
  return compact;
}

function normalizeAlertBgOverrideCss(bgOverrideRgba) {
  if (!Array.isArray(bgOverrideRgba) || bgOverrideRgba.length < 4) {
    return '';
  }
  const r = Math.max(0, Math.min(255, Math.round(Number(bgOverrideRgba[0]) || 0)));
  const g = Math.max(0, Math.min(255, Math.round(Number(bgOverrideRgba[1]) || 0)));
  const b = Math.max(0, Math.min(255, Math.round(Number(bgOverrideRgba[2]) || 0)));
  const rawA = Number(bgOverrideRgba[3]);
  let alpha = 1;
  if (Number.isFinite(rawA)) {
    if (rawA > 0 && rawA < 1 && !Number.isInteger(rawA)) {
      alpha = Number(rawA.toFixed(4));
    } else {
      alpha = Number((Math.max(0, Math.min(255, Math.round(rawA))) / 255).toFixed(4));
    }
  }
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

function detectIsLightCssColor(rawColor) {
  const s = String(rawColor || '').trim();
  if (!s) return false;
  const hex6 = /^#([0-9a-f]{6})(?:[0-9a-f]{2})?$/i.exec(s);
  if (hex6) {
    const n = parseInt(hex6[1], 16);
    const r = (n >> 16) & 255;
    const g = (n >> 8) & 255;
    const b = n & 255;
    return 0.299 * r + 0.587 * g + 0.114 * b >= 175;
  }
  const hex3 = /^#([0-9a-f]{3})(?:[0-9a-f])?$/i.exec(s);
  if (hex3) {
    const r = parseInt(hex3[1][0] + hex3[1][0], 16);
    const g = parseInt(hex3[1][1] + hex3[1][1], 16);
    const b = parseInt(hex3[1][2] + hex3[1][2], 16);
    return 0.299 * r + 0.587 * g + 0.114 * b >= 175;
  }
  const rgba = /^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*[,/]\s*([0-9.]+))?\s*\)/i.exec(
    s
  );
  if (rgba) {
    const r = Number(rgba[1]);
    const g = Number(rgba[2]);
    const b = Number(rgba[3]);
    const a = rgba[4] !== undefined ? Number(rgba[4]) : 1;
    if (Number.isFinite(a) && a < 0.35) return false;
    return 0.299 * r + 0.587 * g + 0.114 * b >= 175;
  }
  return false;
}

function extractAlertAvatarInitial(username) {
  const chars = Array.from(String(username || '').trim());
  for (const ch of chars) {
    if (/[\p{L}\p{N}]/u.test(ch)) {
      return ch.toUpperCase();
    }
  }
  return 'U';
}

function defaultAlertBadgeText(kind, count) {
  if (kind === 'gift') {
    return count > 1 ? `GIFT x${count}` : 'GIFT';
  }
  if (kind === 'share') return 'SHARED LIVE';
  if (kind === 'like') return 'LIKED LIVE';
  return 'NEW FOLLOWER';
}

function isAllowedAlertCardNavigationUrl(rawUrl) {
  const s = String(rawUrl || '').trim();
  if (!s) return false;
  if (/^about:blank(?:[#?].*)?$/i.test(s)) return true;
  return /^data:text\/html[,;]/i.test(s);
}

function buildAlertCardHtmlDocument(params = {}) {
  const p = params && typeof params === 'object' ? params : {};
  const rawKind = String(p.kind || 'follow').trim().toLowerCase();
  const kind = ALLOWED_ALERT_CARD_KINDS.has(rawKind) ? rawKind : 'follow';
  const lightCard = Boolean(p.lightCard);
  const count = Math.max(0, Math.trunc(Number(p.count) || 0));
  const diamonds = Math.max(0, Math.trunc(Number(p.diamonds) || 0));

  const rawUsername = String(p.username === undefined || p.username === null ? '' : p.username).trim() || 'Viewer';
  const rawBodyText = String(p.bodyText === undefined || p.bodyText === null ? '' : p.bodyText).trim();
  const rawBadgeInput =
    p.badgeText !== undefined && p.badgeText !== null ? String(p.badgeText).trim() : '';
  const rawBadgeText = rawBadgeInput || defaultAlertBadgeText(kind, count);

  const escapedUsername = escapeAlertHtml(rawUsername);
  const escapedBodyText = escapeAlertHtml(rawBodyText);
  const escapedBadgeText = escapeAlertHtml(rawBadgeText);
  const escapedInitial = escapeAlertHtml(extractAlertAvatarInitial(rawUsername));

  const safeCustomCss = sanitizeAlertCustomCss(p.customCss);
  const safeAvatarDataUrl = sanitizeAlertImageDataUrl(p.avatarDataUrl);
  const safeBgImageDataUrl = sanitizeAlertImageDataUrl(p.bgImageDataUrl);
  const bgOverrideCss = normalizeAlertBgOverrideCss(p.bgOverrideRgba);

  const customCardBgMatch = /--card-bg\s*:\s*([^;}\n]+)/i.exec(safeCustomCss);
  const inferredLightSurface =
    lightCard ||
    (customCardBgMatch ? detectIsLightCssColor(customCardBgMatch[1]) : detectIsLightCssColor(bgOverrideCss));

  const defaultCardBg =
    bgOverrideCss || (lightCard ? 'rgba(250, 250, 252, 0.96)' : 'rgba(18, 22, 31, 0.94)');
  const defaultCardText = inferredLightSurface ? '#0f172a' : '#f8fafc';
  const defaultCardSubtext = inferredLightSurface
    ? 'rgba(15, 23, 42, 0.78)'
    : 'rgba(248, 250, 252, 0.82)';

  const bgImageRule = safeBgImageDataUrl
    ? bgOverrideCss
      ? `  background-image: linear-gradient(${bgOverrideCss}, ${bgOverrideCss}), url("${safeBgImageDataUrl}");\n  background-position: center;\n  background-size: cover;\n  background-repeat: no-repeat;\n`
      : `  background-image: url("${safeBgImageDataUrl}");\n  background-position: center;\n  background-size: cover;\n  background-repeat: no-repeat;\n`
    : '';

  const avatarInnerHtml = safeAvatarDataUrl
    ? `<img class="alert-avatar-img avatar-img" src="${safeAvatarDataUrl}" alt="" />`
    : `<span class="alert-avatar-initial avatar-initial">${escapedInitial}</span>`;

  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'" />
<style id="alert-base-css">
:root {
  --card-bg: ${defaultCardBg};
  --card-text: ${defaultCardText};
  --card-subtext: ${defaultCardSubtext};
  --avatar-size: 68px;
  --avatar-radius: 999px;
  --card-padding: 14px 20px;
  --card-gap: 16px;
  --username-size: 22px;
  --message-size: 15px;
  --badge-display: inline-flex;
  --card-shadow: 0 8px 22px rgba(0, 0, 0, 0.2);
  --card-direction: row;
  --text-align: left;
  --accent-bar-width: 4px;
  --card-radius: 10px;
  --border-width: 2px;
  --follow-color: #10b981;
  --gift-color: #f59e0b;
  --share-color: #38bdf8;
  --like-color: #f43f5e;
  --accent-color: var(--${kind}-color);
}
*, *::before, *::after {
  box-sizing: border-box;
}
html, body {
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  background: transparent;
  overflow: hidden;
  font-family: 'Segoe UI', Inter, system-ui, -apple-system, sans-serif;
  -webkit-font-smoothing: antialiased;
}
.alert-root {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: stretch;
  padding: 6px;
}
.alert-card {
  position: relative;
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  flex-direction: var(--card-direction);
  text-align: var(--text-align);
  gap: var(--card-gap);
  padding: var(--card-padding);
  background: var(--card-bg);
${bgImageRule}  color: var(--card-text);
  border-radius: var(--card-radius);
  border: var(--border-width) solid color-mix(in srgb, var(--accent-color) 45%, transparent);
  border-left: calc(var(--border-width) + var(--accent-bar-width)) solid var(--accent-color);
  box-shadow: var(--card-shadow);
  overflow: hidden;
}
.alert-avatar {
  width: var(--avatar-size);
  height: var(--avatar-size);
  flex: 0 0 var(--avatar-size);
  border-radius: var(--avatar-radius);
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  background: color-mix(in srgb, var(--accent-color) 18%, rgba(15, 23, 42, 0.14));
  border: 2px solid var(--accent-color);
  color: var(--card-text);
  font-weight: 800;
  font-size: 26px;
}
.alert-avatar img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.alert-content {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 3px;
}
.alert-badge {
  display: var(--badge-display);
  align-self: flex-start;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--accent-color) 16%, transparent);
  color: var(--accent-color);
  font-size: 11px;
  font-weight: 800;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  line-height: 1.3;
}
.alert-username {
  color: var(--card-text);
  font-size: var(--username-size);
  font-weight: 800;
  line-height: 1.2;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.alert-message {
  color: var(--card-subtext, var(--card-text));
  font-size: var(--message-size);
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
<style id="alert-user-css">${safeCustomCss}</style>
<style id="alert-anim-settle">*, *::before, *::after, html body.alert-body, html body.alert-body *, html body.alert-body *::before, html body.alert-body *::after, html body.alert-body .alert-root .alert-card.card, html body#alert-body-root.alert-body, html body#alert-body-root.alert-body *, html body#alert-body-root.alert-body *::before, html body#alert-body-root.alert-body *::after, html body#alert-body-root.alert-body .alert-root .alert-card.card { animation-delay: -60s !important; animation-duration: 0s !important; animation-fill-mode: both !important; animation-play-state: paused !important; transition-delay: 0s !important; transition-duration: 0s !important; }</style>
</head>
<body class="alert-body ${kind} ${lightCard ? 'light' : 'dark'}" data-kind="${kind}" data-count="${count}" data-diamonds="${diamonds}" id="alert-body-root">
  <div class="alert-root ${kind}" data-kind="${kind}">
    <div class="alert-card card ${kind}" data-kind="${kind}" data-username-length="${Array.from(rawUsername).length}" data-has-avatar="${Boolean(safeAvatarDataUrl)}" data-has-message="${Boolean(rawBodyText)}">
      <div class="alert-avatar avatar">${avatarInnerHtml}</div>
      <div class="alert-content content">
        <div class="alert-badge badge">${escapedBadgeText}</div>
        <div class="alert-title alert-username username">${escapedUsername}</div>
        <div class="alert-message message">${escapedBodyText}</div>
      </div>
    </div>
  </div>
</body>
</html>`;
}

function createAlertCardRenderer(options = {}) {
  const opts = options && typeof options === 'object' ? options : {};
  const BrowserWin = opts.BrowserWindow;
  const sessionMod = opts.session || null;
  const fsMod = opts.fs || fs;
  const pathMod = opts.path || path;
  const partitionName = String(opts.partition || 'persist:browser-sources');
  const targetState = opts.state && typeof opts.state === 'object' ? opts.state : null;
  const checkShuttingDown =
    typeof opts.isShuttingDown === 'function' ? opts.isShuttingDown : () => false;
  const idleTimeoutMs = Math.max(50, Number(opts.idleTimeoutMs) || ALERT_CARD_IDLE_TIMEOUT_MS);
  const settleTimeoutMs = Math.max(
    20,
    Number(opts.settleTimeoutMs) || ALERT_CARD_FONT_SETTLE_TIMEOUT_MS
  );

  let alertWin = null;
  let idleTimer = null;
  let renderChain = Promise.resolve();
  let permissionsConfigured = false;

  function ensurePartitionPermissions() {
    if (permissionsConfigured) return;
    permissionsConfigured = true;
    const ses =
      sessionMod && typeof sessionMod.fromPartition === 'function'
        ? sessionMod.fromPartition(partitionName)
        : null;
    if (!ses) return;
    if (typeof ses.setPermissionRequestHandler === 'function') {
      ses.setPermissionRequestHandler((_wc, _perm, cb) => cb(false));
    }
    if (typeof ses.setPermissionCheckHandler === 'function') {
      ses.setPermissionCheckHandler(() => false);
    }
  }

  function destroyAlertCardWindow() {
    if (idleTimer) {
      clearTimeout(idleTimer);
      idleTimer = null;
    }
    const win = alertWin;
    alertWin = null;
    if (targetState) {
      targetState.alertCardWin = null;
    }
    if (win) {
      try {
        if (typeof win.isDestroyed !== 'function' || !win.isDestroyed()) {
          win.destroy();
        }
      } catch {
        // Best-effort cleanup of offscreen alert card window.
      }
    }
  }

  function ensureAlertWindow(width, height) {
    if (typeof BrowserWin !== 'function') {
      return null;
    }
    if (alertWin && (typeof alertWin.isDestroyed !== 'function' || !alertWin.isDestroyed())) {
      return alertWin;
    }
    ensurePartitionPermissions();
    const win = new BrowserWin({
      width,
      height,
      useContentSize: true,
      show: false,
      enableLargerThanScreen: true,
      skipTaskbar: true,
      frame: false,
      transparent: true,
      backgroundColor: '#00000000',
      webPreferences: {
        offscreen: true,
        partition: partitionName,
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        backgroundThrottling: false,
      },
    });
    if (typeof win.setContentSize === 'function') {
      win.setContentSize(width, height);
    }
    if (win.webContents) {
      if (
        win.webContents.session &&
        typeof win.webContents.session.setPermissionRequestHandler === 'function' &&
        !sessionMod
      ) {
        win.webContents.session.setPermissionRequestHandler((_wc, _perm, cb) => cb(false));
      }
      if (typeof win.webContents.setBackgroundThrottling === 'function') {
        try {
          win.webContents.setBackgroundThrottling(false);
        } catch {}
      }
      if (typeof win.webContents.setAudioMuted === 'function') {
        try {
          win.webContents.setAudioMuted(true);
        } catch {}
      }
      if (typeof win.webContents.setFrameRate === 'function') {
        try {
          win.webContents.setFrameRate(30);
        } catch {}
      }
      if (typeof win.webContents.setWindowOpenHandler === 'function') {
        win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      }
      if (typeof win.webContents.on === 'function') {
        const blockTopNavigation = (event, navUrl) => {
          if (!isAllowedAlertCardNavigationUrl(navUrl)) {
            if (event && typeof event.preventDefault === 'function') {
              event.preventDefault();
            }
          }
        };
        win.webContents.on('will-navigate', blockTopNavigation);
        win.webContents.on('will-redirect', blockTopNavigation);
        win.webContents.on('render-process-gone', () => {
          if (alertWin === win) {
            destroyAlertCardWindow();
          }
        });
      }
      if (typeof win.webContents.startPainting === 'function') {
        try {
          win.webContents.startPainting();
        } catch {}
      }
    }
    if (typeof win.on === 'function') {
      win.on('closed', () => {
        if (alertWin === win) {
          alertWin = null;
          if (targetState) {
            targetState.alertCardWin = null;
          }
        }
      });
    }
    alertWin = win;
    if (targetState) {
      targetState.alertCardWin = win;
    }
    return win;
  }

  function renderAlertCard(params = {}) {
    let outPath;
    try {
      outPath = validateAlertCardOutPath(params && params.outPath);
    } catch (validationErr) {
      return Promise.reject(validationErr);
    }
    const { width, height } = clampAlertCardDimensions(
      params && params.width,
      params && params.height
    );
    const html = buildAlertCardHtmlDocument({ ...params, width, height });

    const task = async () => {
      if (checkShuttingDown()) {
        throw new Error('Bridge is shutting down.');
      }
      if (idleTimer) {
        clearTimeout(idleTimer);
        idleTimer = null;
      }
      try {
        const win = ensureAlertWindow(width, height);
        if (!win) {
          throw new Error('BrowserWindow is unavailable for Alert Card rendering.');
        }
        if (typeof win.setContentSize === 'function') {
          win.setContentSize(width, height);
        }
        const dataUrl = `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
        await win.loadURL(dataUrl);
        if (checkShuttingDown() || (typeof win.isDestroyed === 'function' && win.isDestroyed())) {
          throw new Error('Alert Card window closed during render.');
        }

        if (win.webContents && typeof win.webContents.executeJavaScript === 'function') {
          let settleTimer = null;
          const fontBudgetMs = Math.max(20, settleTimeoutMs - 80);
          const settleScript = `(async () => {
            const settleAllAnimations = () => {
              if (typeof document !== 'undefined' && typeof document.getAnimations === 'function') {
                for (const a of document.getAnimations({ subtree: true })) {
                  try {
                    a.finish();
                  } catch {
                    try {
                      a.currentTime = 60000;
                      a.pause();
                    } catch {}
                  }
                }
              }
            };
            settleAllAnimations();
            try {
              if (document.fonts && document.fonts.ready) {
                await Promise.race([
                  document.fonts.ready,
                  new Promise((r) => setTimeout(r, ${fontBudgetMs})),
                ]);
              }
            } catch {}
            settleAllAnimations();
            await new Promise((resolve) => {
              let done = false;
              const finish = () => { if (!done) { done = true; resolve(true); } };
              setTimeout(finish, 80);
              if (typeof requestAnimationFrame === 'function') {
                requestAnimationFrame(() => {
                  settleAllAnimations();
                  requestAnimationFrame(finish);
                });
              } else {
                finish();
              }
            });
            return true;
          })()`;
          await Promise.race([
            Promise.resolve(win.webContents.executeJavaScript(settleScript, true)).catch(
              () => false
            ),
            new Promise((resolve) => {
              settleTimer = setTimeout(() => resolve(false), settleTimeoutMs);
            }),
          ]);
          if (settleTimer) {
            clearTimeout(settleTimer);
          }
        }

        if (checkShuttingDown() || (typeof win.isDestroyed === 'function' && win.isDestroyed())) {
          throw new Error('Alert Card window closed before capture.');
        }

        let img = await win.webContents.capturePage();
        if (
          (!img || (typeof img.isEmpty === 'function' && img.isEmpty())) &&
          !checkShuttingDown()
        ) {
          await new Promise((r) => setTimeout(r, 40));
          img = await win.webContents.capturePage();
        }
        if (!img || (typeof img.isEmpty === 'function' && img.isEmpty())) {
          throw new Error('Captured Alert Card image was empty.');
        }
        const sz = typeof img.getSize === 'function' ? img.getSize() : { width, height };
        const finalImg =
          (sz.width === width && sz.height === height) || typeof img.resize !== 'function'
            ? img
            : img.resize({ width, height, quality: 'best' });
        const pngBuf = finalImg.toPNG();
        if (!pngBuf || pngBuf.length === 0) {
          throw new Error('Alert Card PNG encoding produced 0 bytes.');
        }

        const outDir = pathMod.dirname(outPath);
        if (outDir) {
          fsMod.mkdirSync(outDir, { recursive: true });
        }
        const tmpPath = `${outPath}.tmp`;
        fsMod.writeFileSync(tmpPath, pngBuf);
        try {
          fsMod.renameSync(tmpPath, outPath);
        } catch (renameErr) {
          try {
            fsMod.copyFileSync(tmpPath, outPath);
            fsMod.unlinkSync(tmpPath);
          } catch {
            try {
              fsMod.unlinkSync(tmpPath);
            } catch {}
            throw renameErr;
          }
        }
        return { ok: true, width, height };
      } finally {
        if (
          !checkShuttingDown() &&
          alertWin &&
          (typeof alertWin.isDestroyed !== 'function' || !alertWin.isDestroyed())
        ) {
          idleTimer = setTimeout(() => {
            idleTimer = null;
            destroyAlertCardWindow();
          }, idleTimeoutMs);
          if (idleTimer && typeof idleTimer.unref === 'function') {
            idleTimer.unref();
          }
        }
      }
    };

    const run = renderChain.then(task, task);
    renderChain = run.then(
      () => {},
      () => {}
    );
    return run;
  }

  return {
    renderAlertCard,
    destroyAlertCardWindow,
    getAlertCardWindow: () => alertWin,
  };
}

module.exports = {
  createMediaSdkInitializer,
  createProtoCodec,
  dispatchRpcLine,
  verifyPipeHelloLine,
  createAuthenticatedPipeServers,
  DEFAULT_TIKTOK_APPEAL_URL,
  validateTikTokAppealUrl,
  resolveTikTokAppealUrl,
  validateBrowserSourceUrl,
  isAllowedBrowserNavigationUrl,
  redactUrl,
  redactInlineUrls,
  sanitizeBrowserLayerId,
  clampBrowserSourceDimensions,
  sanitizeBrowserUserAgent,
  isSolidOpaqueWhiteBgra,
  isImageBackedLayerKind,
  buildSceneLayerSignature,
  IPC_CACHE_TAG_IV,
  computeIpcCacheTag,
  browserFrameArtifactFilenames,
  isManagedBrowserFrameFile,
  deleteBrowserFrameFiles,
  cleanupStaleBrowserFrameFiles,
  normalizeConsoleMessageArgs,
  BROWSER_DEBUG_LOG_MAX_BYTES,
  BROWSER_DEBUG_LOG_KEEP_BYTES,
  truncateDebugLogBuffer,
  buildBrowserVisibilityOverrideScript,
  ST_SURFACE_RETRY_COOLDOWN_MS,
  shouldSkipStSurfaceRetry,
  ALERT_CARD_DEFAULT_WIDTH,
  ALERT_CARD_DEFAULT_HEIGHT,
  ALERT_CARD_IDLE_TIMEOUT_MS,
  ALERT_CARD_FONT_SETTLE_TIMEOUT_MS,
  clampAlertCardDimensions,
  validateAlertCardOutPath,
  escapeAlertHtml,
  sanitizeAlertCustomCss,
  sanitizeAlertImageDataUrl,
  normalizeAlertBgOverrideCss,
  isAllowedAlertCardNavigationUrl,
  buildAlertCardHtmlDocument,
  createAlertCardRenderer,
};
