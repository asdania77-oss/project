'use strict';
/**
 * DWDA overlay plugin endpoints — reference implementation + local test rig.
 *
 * IMPORTANT (v1.6.12 integration): port 127.0.0.1:8767 is owned by the Rust
 * exe (crates/studio-app/src/sisi_server.rs), NOT by this bridge. The routes
 * below must be ported into sisi_server.rs by whoever owns crates/; this
 * module is the executable spec for that port and the harness used to verify
 * behavior locally. See bridge/OVERLAY-INTEGRATION.md.
 *
 * Routes (all same-origin, localhost only, NO sisi token involved — the
 * token is never read, required, or exposed here):
 *   GET  /overlay/_frame/<style-id>        full-canvas transparent frame page
 *   GET  /overlay/<plugin-id>/events       SSE push of live events (own quota)
 *   GET  /overlay/<plugin-id>/<path...>    static files of an installed pack
 *   POST /overlay/test                     inject a SIMULATED event, overlay
 *                                          channel only, marked simulated:true
 *
 * Installed packs live in <userdata>/extensions/<plugin-id>/ (Extension Hub,
 * registry <userdata>/extensions/installed.json). userdata resolves exactly
 * like the app: TTL_USERDATA_DIR env, else <project_root>/.userdata
 * (crates/studio-core/src/session_import.rs::resolve_userdata_dir).
 *
 * Event shape is the app's existing live-event JSON, passed through as-is:
 *   {seq, ts, ts_ms, kind: chat|join|gift|like|share|follow|subscribe,
 *    id, user_id, name, display_id, text, gift_name, count, diamonds}
 * Simulated events add simulated:true. No replay on connect: an overlay
 * must not re-fire old gift alerts when a scene is (re)loaded.
 */

const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');

const MAX_OVERLAY_CLIENTS = 8; // separate quota; /events (sisi) keeps its own
const MAX_TEST_BODY_BYTES = 4096;
const TEST_KINDS = new Set(['gift', 'follow', 'share', 'chat', 'like', 'join']);

const CONTENT_TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon',
  '.mp3': 'audio/mpeg',
  '.wav': 'audio/wav',
  '.ogg': 'audio/ogg',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.txt': 'text/plain; charset=utf-8',
};

// Overlay pages are third-party HTML/CSS/JS. Keep them same-origin: no
// external fetch/XHR/WebSocket, no form posts out, no framing by others.
// Gift images may come from an https URL in the event, hence img-src https:.
const OVERLAY_CSP =
  "default-src 'self'; script-src 'self' 'unsafe-inline'; " +
  "style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; " +
  "media-src 'self' data:; font-src 'self' data:; connect-src 'self'; " +
  "form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

/** Same id rules as studio-core extensions::sanitize_extension_id, but
 *  strict: the URL id must already be canonical, never silently rewritten. */
function isValidPluginId(id) {
  return (
    typeof id === 'string' &&
    /^[a-z0-9][a-z0-9_-]{0,63}$/.test(id) &&
    id !== 'installed' &&
    id !== '_frame'
  );
}

/* ------------------------------------------------------------------ frames */

const FRAME_STYLES = {
  neon:    { a: '#00e5ff', b: '#ff2ea6', glow: 'rgba(0,229,255,.85)',  deco: 'corner' },
  gold:    { a: '#f6d365', b: '#b8860b', glow: 'rgba(246,211,101,.8)', deco: 'corner' },
  pink:    { a: '#ffb6d9', b: '#ff5fa2', glow: 'rgba(255,95,162,.75)', deco: 'dots' },
  minimal: { a: '#ffffff', b: '#9aa3ad', glow: 'rgba(255,255,255,.35)', deco: 'none' },
  gaming:  { a: '#7CFC00', b: '#00b3ff', glow: 'rgba(124,252,0,.8)',   deco: 'angle' },
  floral:  { a: '#ffd1e8', b: '#7ecb7e', glow: 'rgba(255,209,232,.8)', deco: 'dots' },
};
const FRAME_STYLE_IDS = [
  ...Object.keys(FRAME_STYLES),
  ...Object.keys(FRAME_STYLES).map((s) => `${s}-wide`),
];

/** Full-viewport transparent frame: border + corner ornaments only, the
 *  center stays fully transparent so it never covers the stream. Scales
 *  with the viewport (vmin units), works portrait and landscape. */
function frameHtml(styleId) {
  const wide = styleId.endsWith('-wide');
  const base = wide ? styleId.slice(0, -'-wide'.length) : styleId;
  const s = FRAME_STYLES[base];
  if (!s) return null;
  const corner =
    s.deco === 'dots'
      ? 'radial-gradient(circle at 0 0, COLOR 0 1.6vmin, transparent 1.7vmin)'
      : 'linear-gradient(135deg, COLOR 0 3.2vmin, transparent 3.3vmin)';
  const corners = ['0 0', '100% 0', '0 100%', '100% 100%']
    .map((pos, i) => {
      const c = i % 2 ? s.b : s.a;
      const grad =
        s.deco === 'angle'
          ? `linear-gradient(${45 + i * 90}deg, ${c} 0 2.6vmin, transparent 2.7vmin)`
          : corner.replace('COLOR', c);
      return `${grad} ${pos} / 9vmin 9vmin no-repeat`;
    })
    .join(',');
  const bg = s.deco === 'none' ? 'none' : corners;
  return `<!DOCTYPE html>
<html lang="id"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>DWDA Frame ${styleId}</title>
<style>
  html,body{margin:0;padding:0;width:100vw;height:100vh;overflow:hidden;background:transparent}
  .frame{position:fixed;inset:0;box-sizing:border-box;pointer-events:none;
    border:.55vmin solid ${s.a};border-radius:2.2vmin;
    box-shadow:inset 0 0 2.4vmin ${s.glow},inset 0 0 .7vmin ${s.b};
    background:${bg}}
  .frame::after{content:"";position:absolute;inset:1.1vmin;border-radius:1.6vmin;
    border:.22vmin solid ${s.b};opacity:.75}
</style></head><body><div class="frame" aria-hidden="true"></div></body></html>
`;
}

/* ------------------------------------------------------------------- hub */

function createOverlayHub() {
  const clients = new Set();
  return {
    get size() { return clients.size; },
    /** Fan one live event out to overlay clients. Slow/dead clients are
     *  dropped, mirroring the sisi hub. Returns false when quota is full. */
    publish(event) {
      const line = `data: ${JSON.stringify(event)}\n\n`;
      for (const res of [...clients]) {
        try {
          if (res.writableLength > 256 * 1024) throw new Error('slow');
          res.write(line);
        } catch {
          clients.delete(res);
          try { res.destroy(); } catch { /* already gone */ }
        }
      }
    },
    subscribe(res) {
      if (clients.size >= MAX_OVERLAY_CLIENTS) return false;
      clients.add(res);
      res.on('close', () => clients.delete(res));
      return true;
    },
  };
}

/* ---------------------------------------------------------------- handler */

function sendJson(res, status, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  res.end(body);
}

function serveStatic(res, extensionsDir, pluginId, rawRest) {
  const packDir = path.join(extensionsDir, pluginId);
  let rel;
  try {
    rel = decodeURIComponent(rawRest || 'index.html');
  } catch {
    return sendJson(res, 400, { ok: false, error: 'bad path' });
  }
  if (rel === '' || rel.endsWith('/')) rel += 'index.html';
  // Reject traversal in every spelling before touching the filesystem.
  if (
    rel.includes('\0') ||
    rel.includes('\\') ||
    path.posix.isAbsolute(rel) ||
    rel.split('/').some((seg) => seg === '..' || seg.startsWith('.'))
  ) {
    return sendJson(res, 403, { ok: false, error: 'forbidden path' });
  }
  const target = path.resolve(packDir, ...rel.split('/'));
  let realPack;
  let realTarget;
  try {
    realPack = fs.realpathSync(packDir);
    realTarget = fs.realpathSync(target); // resolves symlinks too
  } catch {
    return sendJson(res, 404, { ok: false, error: 'not found' });
  }
  if (realTarget !== realPack && !realTarget.startsWith(realPack + path.sep)) {
    return sendJson(res, 403, { ok: false, error: 'forbidden path' });
  }
  let stat;
  try {
    stat = fs.statSync(realTarget);
  } catch {
    return sendJson(res, 404, { ok: false, error: 'not found' });
  }
  if (!stat.isFile()) return sendJson(res, 404, { ok: false, error: 'not found' });
  const type = CONTENT_TYPES[path.extname(realTarget).toLowerCase()] || 'application/octet-stream';
  res.writeHead(200, {
    'Content-Type': type,
    'Content-Length': stat.size,
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
    'Content-Security-Policy': OVERLAY_CSP,
  });
  fs.createReadStream(realTarget).pipe(res);
}

function handleTestInject(req, res, hub) {
  const chunks = [];
  let size = 0;
  req.on('data', (chunk) => {
    size += chunk.length;
    if (size > MAX_TEST_BODY_BYTES) req.destroy();
    else chunks.push(chunk);
  });
  req.on('end', () => {
    let body = {};
    try {
      body = JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}');
    } catch {
      return sendJson(res, 400, { ok: false, error: 'invalid JSON' });
    }
    const kind = TEST_KINDS.has(body.kind) ? body.kind : 'gift';
    const str = (v, dflt, max) =>
      typeof v === 'string' && v.trim() ? v.trim().slice(0, max) : dflt;
    const num = (v, dflt, max) =>
      Number.isFinite(v) ? Math.max(0, Math.min(max, Math.floor(v))) : dflt;
    const event = {
      ts: Math.floor(Date.now() / 1000),
      ts_ms: Date.now(),
      kind,
      id: `sim-${Date.now()}`,
      user_id: 'simulated',
      name: str(body.name, 'Penonton Simulasi', 64),
      display_id: 'simulasi',
      text: str(body.text, kind === 'chat' ? 'Halo, ini chat simulasi!' : '', 200),
      gift_name: str(body.gift_name, 'Rose', 64),
      count: num(body.count, 1, 9999),
      diamonds: num(body.diamonds, 1, 1000000),
      simulated: true, // overlay channel only; never enters /events or files
    };
    hub.publish(event);
    sendJson(res, 200, { ok: true, simulated: true, delivered_to: hub.size });
  });
}

/**
 * Returns true when the request was an overlay route (handled here),
 * false otherwise so the host server keeps its own routing untouched.
 */
function createOverlayHandler({ extensionsDir, hub = createOverlayHub() } = {}) {
  if (!extensionsDir) throw new Error('extensionsDir is required');
  const handler = (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1');
    const pathname = url.pathname;
    if (!pathname.startsWith('/overlay/') && pathname !== '/overlay') return false;

    if (pathname === '/overlay/test') {
      if (req.method !== 'POST') {
        sendJson(res, 405, { ok: false, error: 'POST only' });
        return true;
      }
      handleTestInject(req, res, hub);
      return true;
    }
    if (req.method !== 'GET') {
      sendJson(res, 405, { ok: false, error: 'GET only' });
      return true;
    }
    const rest = pathname.slice('/overlay/'.length);
    const slash = rest.indexOf('/');
    const head = slash === -1 ? rest : rest.slice(0, slash);
    const tail = slash === -1 ? '' : rest.slice(slash + 1);

    if (head === '_frame') {
      const html = frameHtml(tail);
      if (!html) {
        sendJson(res, 404, { ok: false, error: 'unknown frame style', styles: FRAME_STYLE_IDS });
        return true;
      }
      res.writeHead(200, {
        'Content-Type': 'text/html; charset=utf-8',
        'Content-Length': Buffer.byteLength(html),
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
        'Content-Security-Policy': OVERLAY_CSP,
      });
      res.end(html);
      return true;
    }

    if (!isValidPluginId(head)) {
      sendJson(res, 404, { ok: false, error: 'unknown plugin' });
      return true;
    }
    if (tail === 'events') {
      if (!hub.subscribe(res)) {
        sendJson(res, 503, { ok: false, error: 'too many overlay clients' });
        return true;
      }
      res.writeHead(200, {
        'Content-Type': 'text/event-stream',
        'Cache-Control': 'no-store',
        Connection: 'keep-alive',
        'X-Accel-Buffering': 'no',
        'X-Content-Type-Options': 'nosniff',
      });
      res.write(': overlay connected\n\n');
      const ping = setInterval(() => {
        try { res.write(': ping\n\n'); } catch { clearInterval(ping); }
      }, 15000);
      res.on('close', () => clearInterval(ping));
      return true;
    }
    serveStatic(res, extensionsDir, head, tail);
    return true;
  };
  handler.hub = hub;
  return handler;
}

function resolveExtensionsDir() {
  const userdata =
    process.env.TTL_USERDATA_DIR && process.env.TTL_USERDATA_DIR.trim()
      ? process.env.TTL_USERDATA_DIR.trim()
      : path.resolve(__dirname, '..', '..', '..', '.userdata');
  return path.join(userdata, 'extensions');
}

module.exports = {
  createOverlayHandler,
  createOverlayHub,
  frameHtml,
  FRAME_STYLE_IDS,
  isValidPluginId,
  resolveExtensionsDir,
  MAX_OVERLAY_CLIENTS,
};

/* Standalone local test rig: node overlay_server.js [--port 18767]
 * [--extensions-dir <dir>]  (defaults: env TTL_USERDATA_DIR/.userdata) */
if (require.main === module) {
  const args = process.argv.slice(2);
  const argVal = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 && args[i + 1] ? args[i + 1] : dflt;
  };
  const port = Number(argVal('--port', '18767'));
  const extensionsDir = argVal('--extensions-dir', resolveExtensionsDir());
  const overlay = createOverlayHandler({ extensionsDir });
  const server = http.createServer((req, res) => {
    if (!overlay(req, res)) sendJson(res, 404, { ok: false });
  });
  server.listen(port, '127.0.0.1', () => {
    console.log(`overlay test rig http://127.0.0.1:${port} extensions=${extensionsDir}`);
  });
}
