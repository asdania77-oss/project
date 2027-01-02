'use strict';

const http = require('node:http');
const crypto = require('node:crypto');
const visuals = require('./visual_sources.js');
const sceneVisual = require('../protocol/scene_visual.js');

const CAMERA_CAPTURE_PARTITION = 'camera-capture';
const AUTO_FIT_PREVIEW_REFRESH_MS = 2000;
const PREVIEW_RENAME_RETRY_DELAY_MS = 120;
const PREVIEW_WRITE_ERR_LOG_INTERVAL_MS = 10000;
const CONSOLE_LOG_WINDOW_MS = 10000;
const CONSOLE_LOG_MAX_PER_WINDOW = 20;
const BROWSER_CAPTURE_SCALE_THRESHOLD = 0.85;
const BROWSER_CAPTURE_SUPERSAMPLE = 1.25;
const BROWSER_CAPTURE_MIN_ZOOM = 0.2;
const BROWSER_CAPTURE_MIN_DIM = 128;
const BROWSER_CAPTURE_RESCALE_GROW_RATIO = 1.2;
const BROWSER_CAPTURE_RESCALE_SHRINK_RATIO = 0.7;
const BROWSER_IDLE_CHECK_INTERVAL_MS = 4000;
const BROWSER_IDLE_TIMEOUT_MS = 8000;
const BROWSER_ACTIVITY_IPC_CHANNEL = 'ttl-browser-activity';

function toEvenClampedDimension(value, minDim, maxDim) {
  const clamped = Math.max(minDim, Math.min(maxDim, Math.round(value)));
  if (clamped % 2 === 0) return clamped;
  return clamped + 1 <= maxDim ? clamped + 1 : Math.max(minDim, clamped - 1);
}

function computeEffectiveBrowserCaptureSize({
  sourceWidth,
  sourceHeight,
  displayWidth,
  displayHeight,
  cropLeft = 0,
  cropTop = 0,
  cropRight = 0,
  cropBottom = 0,
  autoFitBounds = false,
} = {}) {
  const srcW = Math.max(16, Math.round(Number(sourceWidth) || 800));
  const srcH = Math.max(16, Math.round(Number(sourceHeight) || 600));
  const hasCrop =
    (Number(cropLeft) || 0) > 0 ||
    (Number(cropTop) || 0) > 0 ||
    (Number(cropRight) || 0) > 0 ||
    (Number(cropBottom) || 0) > 0;
  const dispW = Number(displayWidth) || 0;
  const dispH = Number(displayHeight) || 0;

  if (Boolean(autoFitBounds) || hasCrop || !(dispW > 0 && dispH > 0)) {
    return { width: srcW, height: srcH, zoom: 1, scaled: false };
  }

  const rawScale = Math.max(dispW / srcW, dispH / srcH);
  if (!Number.isFinite(rawScale) || rawScale >= BROWSER_CAPTURE_SCALE_THRESHOLD) {
    return { width: srcW, height: srcH, zoom: 1, scaled: false };
  }

  const zoom = Math.max(BROWSER_CAPTURE_MIN_ZOOM, Math.min(1, rawScale * BROWSER_CAPTURE_SUPERSAMPLE));
  if (zoom >= 0.999) {
    return { width: srcW, height: srcH, zoom: 1, scaled: false };
  }

  const minW = Math.min(srcW, BROWSER_CAPTURE_MIN_DIM);
  const minH = Math.min(srcH, BROWSER_CAPTURE_MIN_DIM);
  const captureW = toEvenClampedDimension(srcW * zoom, minW, srcW);
  const captureH = toEvenClampedDimension(srcH * zoom, minH, srcH);
  if (captureW >= srcW && captureH >= srcH) {
    return { width: srcW, height: srcH, zoom: 1, scaled: false };
  }

  return {
    width: captureW,
    height: captureH,
    zoom: Number(zoom.toFixed(4)),
    scaled: true,
  };
}

// Capture route for a browser visual. A regular web page with an
// achromatic key does not key itself, so it must take the paint path
// where the bridge keys the bitmap. The capture-key page (window/game/
// monitor chroma) already keys in its WebGL canvas, exactly like the
// media/image/camera keying pages, so it takes the native ls_browser
// texture path: routing it through paint instead swapped a full-frame
// PNG image source up to 30x/s (visible flicker in Program, double
// keying) and flooded the shared serialize queue that scene sync /
// Transition also waits on (layer seemingly never sent to Program).
function browserCaptureRoute({ colorKeySpec = null, captureKey = false, nativeAvailable = false } = {}) {
  if (!nativeAvailable) return 'paint';
  if (colorKeySpec && !captureKey) return 'paint';
  return 'native';
}

function shouldRescaleBrowserCapture(currentCapture, nextCapture) {
  if (!currentCapture || !nextCapture) return false;
  if (
    currentCapture.width === nextCapture.width &&
    currentCapture.height === nextCapture.height &&
    Math.abs((Number(currentCapture.zoom) || 1) - (Number(nextCapture.zoom) || 1)) < 0.001
  ) {
    return false;
  }
  if (currentCapture.scaled && !nextCapture.scaled) return true;
  if (
    nextCapture.width > currentCapture.width * BROWSER_CAPTURE_RESCALE_GROW_RATIO ||
    nextCapture.height > currentCapture.height * BROWSER_CAPTURE_RESCALE_GROW_RATIO
  ) {
    return true;
  }
  if (
    nextCapture.width < currentCapture.width * BROWSER_CAPTURE_RESCALE_SHRINK_RATIO ||
    nextCapture.height < currentCapture.height * BROWSER_CAPTURE_RESCALE_SHRINK_RATIO
  ) {
    return true;
  }
  return false;
}

function isTransparentBrowserBounds(bounds) {
  return (
    Array.isArray(bounds) &&
    bounds.length === 4 &&
    bounds[0] === 0 &&
    bounds[1] === 0 &&
    bounds[2] === 0 &&
    bounds[3] === 0
  );
}

function shouldPauseIdleBrowserCapture({
  native = false,
  isCamera = false,
  readyToPaint = false,
  capturePaused = false,
  lastActivityAt = 0,
  nowMs = 0,
  isAudible = false,
  bounds = null,
  idleTimeoutMs = BROWSER_IDLE_TIMEOUT_MS,
} = {}) {
  if (!native || isCamera || !readyToPaint || capturePaused || isAudible) {
    return false;
  }
  if (!Number.isFinite(lastActivityAt) || !Number.isFinite(nowMs)) {
    return false;
  }
  if (nowMs - lastActivityAt < idleTimeoutMs) {
    return false;
  }
  return isTransparentBrowserBounds(bounds);
}

function resolveBrowserSampleIntervalMs(editorSampleMs, autoFit) {
  if (editorSampleMs === 0) return 0;
  const raw =
    editorSampleMs === undefined || editorSampleMs === null
      ? 250
      : Number(editorSampleMs);
  if (!Number.isFinite(raw) || raw <= 0) return 0;
  return autoFit ? Math.max(250, raw) : raw;
}

function shouldWriteAutoFitPreview({
  bounds,
  boundsChanged,
  previewDirty,
  lastPreviewWriteAt,
  nowMs,
  refreshIntervalMs = AUTO_FIT_PREVIEW_REFRESH_MS,
}) {
  if (boundsChanged || previewDirty || !lastPreviewWriteAt) return true;
  const hasVisible =
    Array.isArray(bounds) &&
    bounds.length === 4 &&
    bounds[2] > bounds[0] &&
    bounds[3] > bounds[1];
  if (!hasVisible) return false;
  return nowMs - lastPreviewWriteAt >= refreshIntervalMs;
}

function isRetryableRenameError(err) {
  const code = String((err && err.code) || '').toUpperCase();
  if (code === 'EPERM' || code === 'EBUSY') return true;
  return /\b(EPERM|EBUSY)\b/i.test(String(err || ''));
}

// Editor coordinates only: the browser viewport and the video sent to the SDK stay intact.
function visibleBrowserRect(image) {
  const size = image.getSize();
  const scale = Math.min(1, 480 / Math.max(size.width, size.height));
  const width = Math.max(1, Math.round(size.width * scale));
  const height = Math.max(1, Math.round(size.height * scale));
  const sample = scale === 1 ? image : image.resize({ width, height, quality: 'good' });
  const pixels = sample.toBitmap({ scaleFactor: 1 });
  if (pixels.length !== width * height * 4) return null;
  let left = width, top = height, right = 0, bottom = 0;
  for (let y = 0; y < height; y++) {
    const row = y * width * 4 + 3;
    let x = 0;
    while (x < width && pixels[row + x * 4] <= 12) x++;
    if (x === width) continue;
    left = Math.min(left, x);
    top = Math.min(top, y);
    bottom = y + 1;
    x = width - 1;
    while (pixels[row + x * 4] <= 12) x--;
    right = Math.max(right, x + 1);
  }
  return right === 0 ? [0, 0, 0, 0] : [left / width, top / height, right / width, bottom / height];
}

function createBrowserSourceRuntime(ctx) {
  const {
    BROWSER_DEBUG_LOG_KEEP_BYTES,
    BROWSER_DEBUG_LOG_MAX_BYTES,
    BROWSER_PREVIEW_MIN_INTERVAL_MS,
    BROWSER_SOURCE_PARTITION,
    BrowserWindow,
    electron,
    app,
    appDir,
    buildBrowserVisibilityOverrideScript,
    buildVisualUniAttrFromLayer,
    callMediaSdk,
    clampBrowserSourceDimensions,
    deleteBrowserFrameFiles,
    fs,
    isAllowedBrowserNavigationUrl,
    isShuttingDown,
    isSolidOpaqueWhiteBgra,
    normalizeConsoleMessageArgs,
    path,
    redactInlineUrls,
    redactUrl,
    sanitizeBrowserLayerId,
    sanitizeBrowserUserAgent,
    sendEvent,
    serialize,
    session,
    state,
    truncateDebugLogBuffer,
    userDataDir,
    validateBrowserSourceUrl,
    webFrameMain,
  } = ctx;
  const checkShuttingDown =
    typeof isShuttingDown === 'function' ? isShuttingDown : () => false;

// 1x1 fully transparent PNG RGBA(0,0,0,0) so ls_image.Create succeeds immediately before first browser paint
const TRANSPARENT_1X1_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=',
  'base64'
);

// One capture service per MediaSDK server, not per layer. An SDK restart
// invalidates the binding even when the editor and browser windows survive.
let capturePid;
let activityIpcListener = null;

function ensureActivityIpcListener() {
  if (activityIpcListener) return;
  const ipcMain = electron && electron.ipcMain;
  if (!ipcMain || typeof ipcMain.on !== 'function') return;
  activityIpcListener = (event) => {
    const sender = event && event.sender;
    if (!sender) return;
    for (const rec of state.browserWindows.values()) {
      if (rec && rec.native && !rec.isCamera && rec.win && !rec.win.isDestroyed()) {
        if (rec.win.webContents === sender) {
          rec.noteActivity?.('ipc');
          break;
        }
      }
    }
  };
  ipcMain.on(BROWSER_ACTIVITY_IPC_CHANNEL, activityIpcListener);
}

function maybeDetachActivityIpcListener() {
  if (!activityIpcListener) return;
  for (const rec of state.browserWindows.values()) {
    if (rec && rec.native && !rec.isCamera) return;
  }
  const ipcMain = electron && electron.ipcMain;
  if (ipcMain && typeof ipcMain.removeListener === 'function') {
    ipcMain.removeListener(BROWSER_ACTIVITY_IPC_CHANNEL, activityIpcListener);
  }
  activityIpcListener = null;
}

async function bindCaptureService(pid) {
  const service = electron.webContents;
  if (capturePid === pid && service.isCaptureServiceAlive()) return;
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('Browser capture setup timed out')), 10000);
    try {
      service.setupCaptureService(pid, () => {
        clearTimeout(timer);
        resolve();
      });
    } catch (err) {
      clearTimeout(timer);
      reject(err);
    }
  });
  if (!service.isCaptureServiceAlive()) throw new Error('Browser capture service did not start');
  capturePid = pid;
}

function destroyBrowserSource(clientId, options = {}) {
  const deleteFiles = Boolean(options && options.deleteFiles);
  const rec = state.browserWindows.get(clientId);
  if (rec) {
    state.browserWindows.delete(clientId);
    if (rec.captureTimer) {
      clearInterval(rec.captureTimer);
      rec.captureTimer = null;
    }
    if (rec.flushTimer) {
      clearTimeout(rec.flushTimer);
      rec.flushTimer = null;
    }
    if (rec.previewTimer) {
      clearTimeout(rec.previewTimer);
      rec.previewTimer = null;
    }
    if (rec.previewRetryTimer) {
      clearTimeout(rec.previewRetryTimer);
      rec.previewRetryTimer = null;
    }
    if (rec.readyTimer) {
      clearTimeout(rec.readyTimer);
      rec.readyTimer = null;
    }
    if (rec.wakeRetryTimer) {
      clearTimeout(rec.wakeRetryTimer);
      rec.wakeRetryTimer = null;
    }
    if (rec.idleTimer) {
      clearInterval(rec.idleTimer);
      rec.idleTimer = null;
    }
    try {
      rec.closeServer?.();
    } catch {
      // Ephemeral color-key media server already closed.
    }
    rec.previewWriteInflight = false;
    rec.pendingPreviewBuf = null;
    rec.pendingImage = null;
    rec.boundsImage = null;
    rec.lastPng = null;
    if (rec.isCamera && rec.win && !rec.win.isDestroyed()) {
      try {
        rec.win.webContents
          .executeJavaScript('window.__ttlStopCam && window.__ttlStopCam()')
          .catch(() => {});
      } catch {
        // Best-effort camera stream release before destroying the host window.
      }
    }
    if (rec.native && !rec.capturePaused && !rec.win.isDestroyed()) {
      try {
        rec.win.webContents.stopCapture();
      } catch (err) {
        rec.logDebug(`stopCapture err=${String(err)}`);
      }
    }
    try {
      if (rec.win && !rec.win.isDestroyed()) {
        rec.win.destroy();
      }
    } catch {
      // Best-effort cleanup: window may already be tearing down.
    }
    rec.closeDebug?.();
    maybeDetachActivityIpcListener();
  }
  if (deleteFiles) {
    sendEvent('browser.status', { layerId: clientId, state: 'closed' });
    const frameDir = path.join(userDataDir, 'browser_frames');
    deleteBrowserFrameFiles(frameDir, clientId, (name, err) => {
      sendEvent('bridge.warn', {
        stage: 'browserSourceCleanup',
        layerId: clientId,
        message: `Failed deleting ${name}: ${String(err)}`,
      });
    });
  }
}

function destroyAllBrowserSources() {
  for (const cid of Array.from(state.browserWindows.keys())) {
    destroyBrowserSource(cid);
  }
}

let browserSourcePartitionInitialized = false;
function ensureBrowserSourceSession() {
  if (browserSourcePartitionInitialized) return;
  browserSourcePartitionInitialized = true;
  if (!session || typeof session.fromPartition !== 'function') return;
  try {
    const partSession = session.fromPartition(BROWSER_SOURCE_PARTITION);
    if (!partSession) return;
    // Deny all sensitive browser permissions (camera, mic, geolocation, clipboard, notifications, etc.)
    // for Browser Source overlays; audio/video playback does not use permission prompts.
    if (typeof partSession.setPermissionRequestHandler === 'function') {
      partSession.setPermissionRequestHandler((_webContents, _permission, callback) => {
        callback(false);
      });
    }
    if (typeof partSession.setPermissionCheckHandler === 'function') {
      partSession.setPermissionCheckHandler(() => false);
    }
    // Trim HTTP cache once per session for the isolated browser-source partition; keep cookies intact.
    if (typeof partSession.clearCache === 'function') {
      partSession.clearCache().catch(() => {});
    }
  } catch {
    // Best-effort lazy partition hardening.
  }
}

async function createBrowserVisualLayer(layer, payload, canvasW, canvasH, fps) {
    const rawUrl = (payload && payload.url) || layer.sourceKey || '';
    const validUrl = validateBrowserSourceUrl(rawUrl);
    if (!validUrl) {
      throw new Error('Invalid browser source URL. Paste the full http:// or https:// overlay link.');
    }
    ensureBrowserSourceSession();
    if (payload?.captureKey) ensureCameraCaptureSession();
    const clientId = String(layer.id || 'browser');
    destroyBrowserSource(clientId);

    // Capture-key pages render at the capped keying size while the
    // layer keeps its logical source size, so crop conversion in
    // resolveLayerWithLiveSourceSize stays correct.
    const { width: bw, height: bh } = payload?.captureKeySize
      ? clampBrowserSourceDimensions(payload.captureKeySize.width, payload.captureKeySize.height)
      : clampBrowserSourceDimensions(layer.sourceWidth, layer.sourceHeight);
    const bfps = Math.max(5, Math.min(payload?.captureKey ? 30 : 60, Math.round(Number(layer.cameraFps) || fps || 30)));
    const muted = Boolean(payload && payload.muted);
    const customCss = String((payload && payload.customCss) || '').trim();
    const pageKeysItself = Boolean(payload?.captureKey);

    const frameDir = path.join(userDataDir, 'browser_frames');
    fs.mkdirSync(frameDir, { recursive: true });
    const safeId = sanitizeBrowserLayerId(clientId);
    const slot0 = path.join(frameDir, `browser_${safeId}_0.png`);
    const slot1 = path.join(frameDir, `browser_${safeId}_1.png`);
    const latestPath = path.join(frameDir, `browser_${safeId}_latest.png`);
    const debugLogPath = path.join(frameDir, `browser_${safeId}_debug.log`);
    let debugLogBytes = 0;
    let pending = "", pendingBytes = 0, timer = null;
    let closed = false;
    const flushDebug = () => {
        clearTimeout(timer);
        timer = null;
        if (!pendingBytes) return;
        const line = pending;
        pending = "";
        pendingBytes = 0;
        try {
          fs.appendFileSync(debugLogPath, line);
          debugLogBytes += Buffer.byteLength(line);
          if (debugLogBytes > BROWSER_DEBUG_LOG_MAX_BYTES) {
            const st = fs.statSync(debugLogPath);
            debugLogBytes = st.size;
            if (st.size > BROWSER_DEBUG_LOG_MAX_BYTES) {
              const raw = fs.readFileSync(debugLogPath);
              const trimmed = truncateDebugLogBuffer(
                raw,
                BROWSER_DEBUG_LOG_MAX_BYTES,
                BROWSER_DEBUG_LOG_KEEP_BYTES
              );
              if (trimmed) {
                fs.writeFileSync(debugLogPath, trimmed);
                debugLogBytes = trimmed.length;
              }
            }
          }
        } catch {
          // Best-effort diagnostic logging; ignore I/O errors to avoid cascading failures.
        }
      };
    const logDebug = msg => {
      if (closed) return;
      const line = '[' + new Date().toISOString() + '] ' + msg + '\n';
      const bytes = Buffer.byteLength(line);
      if (pendingBytes + bytes > 65536) flushDebug();
      pending += line;
      pendingBytes += bytes;
      if (pendingBytes >= 65536) flushDebug();
      else if (!timer) {
        timer = setTimeout(flushDebug, 1000);
        timer.unref?.();
      }
    };
      try {
        const initLine = `[${new Date().toISOString()}] init url=${redactUrl(validUrl)} size=${bw}x${bh}@${bfps} partition=${BROWSER_SOURCE_PARTITION}\n`;
        fs.writeFileSync(debugLogPath, initLine);
        debugLogBytes = Buffer.byteLength(initLine);
      } catch {
        // Best-effort debug log initialization.
      }

      const capturePlan = computeEffectiveBrowserCaptureSize({
        sourceWidth: bw,
        sourceHeight: bh,
        displayWidth: layer.width,
        displayHeight: layer.height,
        cropLeft: layer.cropLeft,
        cropTop: layer.cropTop,
        cropRight: layer.cropRight,
        cropBottom: layer.cropBottom,
        // Capture-key texture must stay exactly source-sized: the entry
        // geometry is authored against winW x winH, a downscaled/zoomed
        // capture texture would misalign the keyed window in Program.
        autoFitBounds: Boolean(payload?.autoFitBounds) || pageKeysItself,
      });

      const openWindow = (offscreen, winW = bw, winH = bh) => new BrowserWindow({
        width: winW,
        height: winH,
        useContentSize: true,
        show: false,
        enableLargerThanScreen: true,
        skipTaskbar: true,
        frame: false,
        transparent: true,
        backgroundColor: '#00000000',
        webPreferences: {
          partition: payload?.captureKey ? CAMERA_CAPTURE_PARTITION : BROWSER_SOURCE_PARTITION,
          offscreen,
          contextIsolation: true,
          nodeIntegration: false,
          // Preload only imports `webFrame` and `ipcRenderer`, both supported in Electron sandboxed preloads.
          sandbox: true,
          backgroundThrottling: false,
          preload: path.join(appDir, 'browser_source_preload.js'),
        },
      });
      // LIVE Studio 1.41.2 main-bundle.js startCaptureBrowserWindow + 8504.a255e9e0.js
      // BrowserVisual. The token is Electron's local capability, never a page-provided path.
      const captureDll = path.resolve(appDir, '../../capture_service_client.dll');
      const plugin = path.join(appDir, 'electron/sdk/lib/MediaSDK_V2/plugins/browser_visual_source.dll');
      let win;
      let res;
      let uniAttr;
      let captureOpts = null;
      const initialCapW = capturePlan.width;
      const initialCapH = capturePlan.height;
      const initialZoom = capturePlan.zoom;
      // Achromatic color key: the native capture texture never exposes
      // pixels to the bridge, so keying happens on the paint-path
      // bitmap before PNG encode (see flushFrame). Force that path.
      const colorKeySpec = pageKeysItself ? sceneVisual.layerChromaKeySpec(layer) : sceneVisual.layerColorKeySpec(layer);
      const nativeAvailable = typeof electron?.webContents.captureServiceName === 'function' &&
        fs.existsSync(captureDll) && fs.existsSync(plugin);
      if (browserCaptureRoute({ colorKeySpec, captureKey: pageKeysItself, nativeAvailable }) === 'native') {
        win = openWindow(false, initialCapW, initialCapH);
        try {
          const token = electron.webContents.captureServiceName();
          if (!token || typeof win.webContents.startCapture !== 'function') {
            throw new Error('Capture service unavailable');
          }
          win.setContentSize(initialCapW, initialCapH);
          if (typeof win.webContents.setZoomFactor === 'function') {
            win.webContents.setZoomFactor(initialZoom);
          }
          // Always describe the real capture texture: source size is the
          // capture size and crop edges (authored in logical source pixels)
          // are converted into capture pixels, matching
          // resolveLayerWithLiveSourceSize for later transform updates.
          const captureLayer = sceneVisual.resolveLayerWithLiveSourceSize(layer, {
            backend: 'ls_browser',
            kind: 'browser',
            captureWidth: initialCapW,
            captureHeight: initialCapH,
          });
          uniAttr = buildVisualUniAttrFromLayer(captureLayer, canvasW, canvasH, fps, 8);
          res = await callMediaSdk('ls_browser.Create', {
            visualUniAttr: uniAttr,
            createParam: { token, captureDll, deviceId: win.webContents.id },
          });
          if (!res?.visualId || res.visualId === '0') throw new Error('No browser visual');
          await bindCaptureService(Number(state.mediaServerPid));
          win.webContents.on('capture_state_changed', (_event, code, status) => {
            logDebug(`capture status=${status} code=${code}`);
          });
          captureOpts = {
            width: initialCapW,
            height: initialCapH,
            pixel_format: 'ARGB',
            resolution_change_policy: 'ANY_WITHIN_LIMIT',
            audio: false,
            sample_rate: 8000,
            frames_per_buffer: 1024,
            buffer_type: 'SharedMemory',
            frame_rate: bfps,
          };
          win.webContents.startCapture(captureOpts);
          logDebug(`capture=native size=${initialCapW}x${initialCapH} zoom=${initialZoom} logical=${bw}x${bh}`);
        } catch (err) {
          win.destroy();
          if (res?.visualId && res.visualId !== '0') {
            await callMediaSdk('ls_visual.Remove', { visualIds: [res.visualId] });
          }
          logDebug(`native capture unavailable: ${String(err)}`);
          win = null;
          captureOpts = null;
        }
      }
      const native = Boolean(win);
      if (!native) {
        // Legacy Lite installations can be repaired in Settings > Stream.
        logDebug('capture=compatibility');
        fs.writeFileSync(slot0, TRANSPARENT_1X1_PNG);
        fs.writeFileSync(latestPath, TRANSPARENT_1X1_PNG);
        // The PNG frames are bw x bh; describe that texture (with crop
        // converted from logical pixels), not the unclamped logical size.
        const imageLayer = sceneVisual.resolveLayerWithLiveSourceSize(layer, {
          backend: 'ls_image',
          kind: 'browser',
          captureWidth: bw,
          captureHeight: bh,
        });
        uniAttr = buildVisualUniAttrFromLayer(imageLayer, canvasW, canvasH, fps, 5);
        res = await callMediaSdk('ls_image.Create', {
          visualUniAttr: uniAttr,
          createParam: { materialParam: { path: slot0, size: { x: bw, y: bh }, loop: true } },
        });
        if (!res?.visualId || res.visualId === '0') throw new Error('No browser overlay visual');
        win = openWindow(true);
      }
      const { visualId } = res;
      // Windows constrains the initial bounds to the work area (e.g. 1080x1032
      // for a 1080x1920 source). Resize the offscreen viewport before navigation.
      if (!native) win.setContentSize(bw, bh);
      try {
        win.webContents.setBackgroundThrottling(false);
      } catch (e) {
        logDebug(`setBackgroundThrottling err=${String(e)}`);
      }
      let consoleWindowStart = 0;
      let consoleWindowCount = 0;
      let consoleSuppressed = 0;
      win.webContents.on('console-message', (...args) => {
        const now = Date.now();
        if (consoleWindowStart === 0 || now - consoleWindowStart >= CONSOLE_LOG_WINDOW_MS) {
          if (consoleSuppressed > 0) {
            logDebug(`console rate-limited (${consoleSuppressed} suppressed)`);
            consoleSuppressed = 0;
          }
          consoleWindowStart = now;
          consoleWindowCount = 0;
        }
        if (consoleWindowCount >= CONSOLE_LOG_MAX_PER_WINDOW) {
          consoleSuppressed += 1;
          return;
        }
        consoleWindowCount += 1;
        const c = normalizeConsoleMessageArgs(...args);
        const safeSource = c.sourceId ? redactUrl(c.sourceId) : '';
        const loc = safeSource ? ` (${safeSource}:${c.line})` : c.line ? ` (line ${c.line})` : '';
        const safeMsg = redactInlineUrls(c.message).slice(0, 1024);
        logDebug(`console[${c.level}] ${safeMsg}${loc}`);
      });
      win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      win.webContents.on('will-navigate', (event, targetUrl) => {
        if (!isAllowedBrowserNavigationUrl(targetUrl)) {
          event.preventDefault();
          logDebug(`will-navigate blocked url=${redactUrl(targetUrl)}`);
        }
      });
      win.webContents.on('will-redirect', (event, targetUrl) => {
        if (!isAllowedBrowserNavigationUrl(targetUrl)) {
          event.preventDefault();
          logDebug(`will-redirect blocked url=${redactUrl(targetUrl)}`);
        }
      });
      win.webContents.on('render-process-gone', (_e, details) => {
        logDebug(`render-process-gone reason=${details && details.reason} exitCode=${details && details.exitCode}`);
      });
      win.webContents.on('did-fail-provisional-load', (_e, code, desc, failedUrl, isMainFrame) => {
        if (code === -3 && isMainFrame !== false) return;
        logDebug(
          `did-fail-provisional-load code=${code} desc=${desc} main=${isMainFrame !== false} url=${redactUrl(failedUrl)}`
        );
      });
      const rawSessionUa =
        (win.webContents.session && win.webContents.session.getUserAgent()) ||
        win.webContents.getUserAgent() ||
        '';
      const cleanUa = sanitizeBrowserUserAgent(rawSessionUa, app.getName());
      if (cleanUa) {
        win.webContents.setUserAgent(cleanUa);
      }
      if (!native) win.webContents.setFrameRate(bfps);
      win.webContents.setAudioMuted(muted);
      const rec = {
        win,
        native,
        visualId,
        sourceId: res.sourceId,
        slot: 1,
        captureWidth: native ? initialCapW : bw,
        captureHeight: native ? initialCapH : bh,
        captureZoom: native ? initialZoom : 1,
        captureScaled: native ? capturePlan.scaled : false,
        captureOpts,
        lastActivityAt: Date.now(),
        capturePaused: false,
        transparentSince: 0,
        idleTimer: null,
        wakeRetryTimer: null,
        idleCheckInflight: false,
        lastPaintAt: 0,
        lastPreviewWriteAt: 0,
        previewWriteInflight: false,
        pendingPreviewBuf: null,
        paintInflight: false,
        paintCount: 0,
        readyToPaint: false,
        finishedLoadAt: 0,
        hadNonWhiteFrame: false,
        pendingImage: null,
        boundsImage: null,
        lastPng: null,
        flushTimer: null,
        previewTimer: null,
        previewRetryTimer: null,
        captureTimer: null,
        readyTimer: null,
        url: validUrl,
        captureKey: pageKeysItself,
        colorKey: Boolean(colorKeySpec),
        colorKeySpec: colorKeySpec || null,
        logDebug, flushDebug, closeDebug() { closed = true; flushDebug(); },
      };
      state.browserWindows.set(clientId, rec);
      if (native) ensureActivityIpcListener();

      const applyCaptureZoom = () => {
        if (!rec.native || win.isDestroyed()) return;
        if (typeof win.webContents.setZoomFactor === 'function') {
          try {
            win.webContents.setZoomFactor(rec.captureZoom);
          } catch (err) {
            logDebug(`setZoomFactor err=${String(err)}`);
          }
        }
      };

      let lastBoundsSampleAt = 0;
      let captureGeneration = 0;
      let pendingSample = null;
      // The editor and idle check may tick together. Keep only an in-flight
      // promise, never a persistent full-resolution NativeImage.
      const sampleNative = () => {
        if (pendingSample) return pendingSample;
        const generation = captureGeneration;
        const request = (async () => {
          const image = await win.webContents.capturePage();
          if (generation !== captureGeneration || checkShuttingDown() ||
              win.isDestroyed() || state.browserWindows.get(clientId) !== rec ||
              !image || image.isEmpty()) return null;
          const bounds = visibleBrowserRect(image);
          return { image, bounds };
        })().finally(() => {
          if (pendingSample === request) pendingSample = null;
        });
        pendingSample = request;
        return request;
      };

      const stopIdleChecker = () => {
        if (rec.idleTimer) {
          clearInterval(rec.idleTimer);
          rec.idleTimer = null;
        }
      };

      const checkIdleCapture = async () => {
        if (
          !rec.native ||
          rec.isCamera ||
          rec.capturePaused ||
          !rec.readyToPaint ||
          rec.idleCheckInflight ||
          checkShuttingDown() ||
          win.isDestroyed() ||
          state.browserWindows.get(clientId) !== rec
        ) {
          return;
        }
        const now = Date.now();
        if (now - rec.lastActivityAt < BROWSER_IDLE_TIMEOUT_MS) return;
        const isAudible =
          typeof win.webContents.isCurrentlyAudible === 'function'
            ? Boolean(win.webContents.isCurrentlyAudible())
            : false;
        if (isAudible) {
          rec.lastActivityAt = now;
          rec.transparentSince = 0;
          return;
        }
        rec.idleCheckInflight = true;
        try {
          let bounds = null;
          if (
            previousBounds &&
            lastBoundsSampleAt > 0 &&
            now - lastBoundsSampleAt <= BROWSER_IDLE_CHECK_INTERVAL_MS
          ) {
            bounds = previousBounds;
          } else if (typeof win.webContents.capturePage === 'function') {
            const sample = await sampleNative();
            if (!sample) return;
            bounds = sample.bounds;
          }
          const afterNow = Date.now();
          const stillAudible =
            typeof win.webContents.isCurrentlyAudible === 'function'
              ? Boolean(win.webContents.isCurrentlyAudible())
              : false;
          if (
            shouldPauseIdleBrowserCapture({
              native: rec.native,
              isCamera: Boolean(rec.isCamera),
              readyToPaint: rec.readyToPaint,
              capturePaused: rec.capturePaused,
              lastActivityAt: rec.lastActivityAt,
              nowMs: afterNow,
              isAudible: stillAudible,
              bounds,
            })
          ) {
            if (!rec.transparentSince) rec.transparentSince = afterNow;
            try {
              win.webContents.stopCapture();
              rec.capturePaused = true;
              stopIdleChecker();
              logDebug('idle-sleep: paused native capture (100% transparent idle)');
            } catch (err) {
              logDebug(`idle-sleep stopCapture err=${String(err)}`);
            } finally { flushDebug(); }
          } else {
            rec.transparentSince = 0;
          }
        } catch (err) {
          logDebug(`idle-sleep check err=${String(err)}`);
        } finally {
          rec.idleCheckInflight = false;
        }
      };

      const startIdleChecker = () => {
        if (!rec.native || rec.isCamera || rec.captureKey || rec.capturePaused || rec.idleTimer) return;
        rec.idleTimer = setInterval(checkIdleCapture, BROWSER_IDLE_CHECK_INTERVAL_MS);
        if (typeof rec.idleTimer?.unref === 'function') {
          rec.idleTimer.unref();
        }
      };

      rec.noteActivity = (reason = 'activity') => {
        const now = Date.now();
        rec.lastActivityAt = now;
        rec.transparentSince = 0;
        if (
          !rec.native ||
          !rec.capturePaused ||
          checkShuttingDown() ||
          win.isDestroyed() ||
          state.browserWindows.get(clientId) !== rec
        ) {
          return;
        }
        if (!rec.captureOpts || typeof win.webContents.startCapture !== 'function') return;
        if (rec.wakeRetryTimer) return;
        try {
          win.webContents.startCapture(rec.captureOpts);
        } catch (err) {
          logDebug(`idle-wake startCapture err=${String(err)}`);
          // Retry once for alerts that produce only a single activity event.
          if (reason !== 'retry') {
            rec.wakeRetryTimer = setTimeout(() => {
              rec.wakeRetryTimer = null;
              rec.noteActivity('retry');
            }, 250);
            rec.wakeRetryTimer.unref?.();
          }
          return;
        }
        rec.capturePaused = false;
        logDebug(`idle-wake: resumed native capture reason=${reason}`);
        startIdleChecker();
      };

      rec.syncDisplayScale = (nextLayer) => {
        if (!rec.native || rec.isCamera || rec.captureKey || win.isDestroyed() || state.browserWindows.get(clientId) !== rec) {
          return {
            width: rec.captureWidth,
            height: rec.captureHeight,
            zoom: rec.captureZoom,
            scaled: rec.captureScaled,
          };
        }
        const nextPlan = computeEffectiveBrowserCaptureSize({
          sourceWidth: bw,
          sourceHeight: bh,
          displayWidth: nextLayer?.width,
          displayHeight: nextLayer?.height,
          cropLeft: nextLayer?.cropLeft,
          cropTop: nextLayer?.cropTop,
          cropRight: nextLayer?.cropRight,
          cropBottom: nextLayer?.cropBottom,
          autoFitBounds: Boolean(nextLayer?.payload?.autoFitBounds),
        });
        const currentPlan = {
          width: rec.captureWidth,
          height: rec.captureHeight,
          zoom: rec.captureZoom,
          scaled: rec.captureScaled,
        };
        if (shouldRescaleBrowserCapture(currentPlan, nextPlan)) {
          captureGeneration++;
          pendingSample = null;
          lastBoundsSampleAt = 0;
          rec.captureWidth = nextPlan.width;
          rec.captureHeight = nextPlan.height;
          rec.captureZoom = nextPlan.zoom;
          rec.captureScaled = nextPlan.scaled;
          rec.captureOpts = {
            ...rec.captureOpts,
            width: nextPlan.width,
            height: nextPlan.height,
          };
          const wasRunning = !rec.capturePaused;
          if (wasRunning && typeof win.webContents.stopCapture === 'function') {
            try {
              win.webContents.stopCapture();
            } catch (err) {
              logDebug(`rescale stopCapture err=${String(err)}`);
            } finally { flushDebug(); }
          }
          try {
            win.setContentSize(nextPlan.width, nextPlan.height);
          } catch (err) {
            logDebug(`rescale setContentSize err=${String(err)}`);
          }
          applyCaptureZoom();
          if (wasRunning && typeof win.webContents.startCapture === 'function') {
            try {
              win.webContents.startCapture(rec.captureOpts);
            } catch (err) {
              logDebug(`rescale startCapture err=${String(err)}`);
            }
          }
          logDebug(`capture-rescale size=${nextPlan.width}x${nextPlan.height} zoom=${nextPlan.zoom}`);
        }
        return {
          width: rec.captureWidth,
          height: rec.captureHeight,
          zoom: rec.captureZoom,
          scaled: rec.captureScaled,
        };
      };

      if (native) {
        startIdleChecker();
        win.webContents.on('did-start-navigation', () => rec.noteActivity('navigation'));
        win.webContents.on('did-navigate', () => applyCaptureZoom());
        win.webContents.on('media-started-playing', () => rec.noteActivity('media'));
        win.webContents.on('audio-state-changed', (_e, audible) => {
          if (audible !== false) rec.noteActivity('audio');
        });
      }

      let lastPreviewErrLogAt = 0;
      let suppressedPreviewErrCount = 0;
      const logPreviewWriteError = (err) => {
        const now = Date.now();
        if (
          lastPreviewErrLogAt === 0 ||
          now - lastPreviewErrLogAt >= PREVIEW_WRITE_ERR_LOG_INTERVAL_MS
        ) {
          const suffix =
            suppressedPreviewErrCount > 0 ? ` (${suppressedPreviewErrCount} suppressed)` : '';
          suppressedPreviewErrCount = 0;
          lastPreviewErrLogAt = now;
          logDebug(`preview write err=${String(err)}${suffix}`);
        } else {
          suppressedPreviewErrCount += 1;
        }
      };

      const finishPreviewWrite = () => {
        rec.previewWriteInflight = false;
        const queued = rec.pendingPreviewBuf;
        rec.pendingPreviewBuf = null;
        if (queued && !checkShuttingDown() && state.browserWindows.get(clientId) === rec) {
          schedulePreviewWrite(queued);
        }
      };

      const renamePreviewLatest = async (tmpLatest) => {
        if (fs.promises && typeof fs.promises.rename === 'function') {
          await fs.promises.rename(tmpLatest, latestPath);
        } else {
          fs.renameSync(tmpLatest, latestPath);
        }
      };

      const writePreviewLatest = (pngBuf) => {
        if (
          !pngBuf ||
          pngBuf.length === 0 ||
          checkShuttingDown() ||
          state.browserWindows.get(clientId) !== rec ||
          rec.previewWriteInflight
        ) {
          return false;
        }
        rec.previewWriteInflight = true;
        const tmpLatest = `${latestPath}.tmp`;
        const doWrite = async () => {
          if (fs.promises && typeof fs.promises.writeFile === 'function') {
            await fs.promises.writeFile(tmpLatest, pngBuf);
          } else {
            fs.writeFileSync(tmpLatest, pngBuf);
          }
          if (checkShuttingDown() || state.browserWindows.get(clientId) !== rec) {
            finishPreviewWrite();
            return;
          }
          try {
            await renamePreviewLatest(tmpLatest);
            rec.lastPreviewWriteAt = Date.now();
            finishPreviewWrite();
          } catch (err) {
            if (
              isRetryableRenameError(err) &&
              !checkShuttingDown() &&
              state.browserWindows.get(clientId) === rec
            ) {
              rec.previewRetryTimer = setTimeout(() => {
                rec.previewRetryTimer = null;
                if (checkShuttingDown() || state.browserWindows.get(clientId) !== rec) {
                  rec.previewWriteInflight = false;
                  return;
                }
                Promise.resolve()
                  .then(() => renamePreviewLatest(tmpLatest))
                  .then(() => {
                    rec.lastPreviewWriteAt = Date.now();
                  })
                  .catch((retryErr) => {
                    logPreviewWriteError(retryErr);
                  })
                  .finally(() => {
                    finishPreviewWrite();
                  });
              }, PREVIEW_RENAME_RETRY_DELAY_MS);
              if (typeof rec.previewRetryTimer?.unref === 'function') {
                rec.previewRetryTimer.unref();
              }
              return;
            }
            logPreviewWriteError(err);
            finishPreviewWrite();
          }
        };
        doWrite().catch((err) => {
          logPreviewWriteError(err);
          finishPreviewWrite();
        });
        return true;
      };

      const schedulePreviewWrite = (pngBuf) => {
        if (rec.previewWriteInflight) {
          rec.pendingPreviewBuf = pngBuf;
          return;
        }
        const now = Date.now();
        const elapsed = now - rec.lastPreviewWriteAt;
        if (elapsed >= BROWSER_PREVIEW_MIN_INTERVAL_MS) {
          if (rec.previewTimer) {
            clearTimeout(rec.previewTimer);
            rec.previewTimer = null;
          }
          writePreviewLatest(pngBuf);
          return;
        }
        if (!rec.previewTimer) {
          rec.previewTimer = setTimeout(() => {
            rec.previewTimer = null;
            if (rec.lastPng && state.browserWindows.get(clientId) === rec) {
              writePreviewLatest(rec.lastPng);
            }
          }, BROWSER_PREVIEW_MIN_INTERVAL_MS - elapsed);
        }
      };

      // Measure only the latest frame, independently of video FPS. Only explicit
      // auto-crop needs a full-resolution PNG; selection never writes a file.
      let autoFit = Boolean(payload?.autoFitBounds);
      let previewDirty = false;
      let lastAutoFitHash = '';
      rec.setAutoFit = (enabled) => {
        if (autoFit === enabled) return;
        autoFit = enabled;
        if (enabled) previewDirty = true;
        rec.updateSampling();
      };
      let previousBounds;
      let sampling = false;
      const sampleBounds = async () => {
        if (
          !rec.readyToPaint ||
          sampling ||
          checkShuttingDown() ||
          win.isDestroyed() ||
          state.editorSampleMs === 0
        ) {
          return;
        }
        const pending = rec.boundsImage;
        if (!native && !pending) return;
        rec.boundsImage = null;
        sampling = true;
        try {
          const sample = native ? await sampleNative() : null;
          const image = native ? sample?.image : pending;
          if (
            !image ||
            !rec.captureTimer ||
            state.editorSampleMs === 0 ||
            state.browserWindows.get(clientId) !== rec ||
            checkShuttingDown() ||
            image.isEmpty()
          ) {
            return;
          }
          const bounds = native ? sample.bounds : visibleBrowserRect(image);
          lastBoundsSampleAt = bounds ? Date.now() : 0;
          if (bounds && !isTransparentBrowserBounds(bounds)) {
            if (rec.capturePaused) {
              rec.noteActivity?.('bounds');
            } else {
              rec.transparentSince = 0;
            }
          }
          const boundsChanged = Boolean(
            bounds && (!previousBounds || bounds.some((v, i) => v !== previousBounds[i]))
          );
          if (boundsChanged) {
            previousBounds = bounds;
            previewDirty = true;
            sendEvent('browser.bounds', { layerId: clientId, bounds });
          }
          if (
            native &&
            autoFit &&
            !rec.previewWriteInflight &&
            shouldWriteAutoFitPreview({
              bounds,
              boundsChanged,
              previewDirty,
              lastPreviewWriteAt: rec.lastPreviewWriteAt,
              nowMs: Date.now(),
            })
          ) {
            const sz = image.getSize();
            const frame =
              sz.width === bw && sz.height === bh
                ? image
                : image.resize({ width: bw, height: bh });
            // Cache check before the PNG encode: an unchanged animated
            // overlay frame (or the 2s auto-fit refresh of a static one)
            // must not re-encode + rewrite the preview file.
            const frameHash = crypto
              .createHash('sha1')
              .update(frame.toBitmap())
              .digest('hex');
            previewDirty = false;
            if (frameHash !== lastAutoFitHash) {
              lastAutoFitHash = frameHash;
              writePreviewLatest(frame.toPNG());
            }
          }
        } catch (err) {
          if (rec.captureTimer) logDebug(`browser bounds sample err=${String(err)}`);
        } finally {
          sampling = false;
        }
      };
      // Adaptive bounds sampling: many browser overlays must not all
      // capturePage on the same 250 ms beat. Each source staggers its
      // start and backs off (up to 4x) while its bounds stay unchanged;
      // any bounds change snaps back to the base interval.
      let boundsStableStreak = 0;
      const sampleBoundsAdaptive = async () => {
        const before = previousBounds;
        await sampleBounds();
        boundsStableStreak =
          previousBounds && previousBounds === before ? boundsStableStreak + 1 : 0;
        if (!rec.captureTimer) return;
        const base = resolveBrowserSampleIntervalMs(state.editorSampleMs, autoFit);
        if (base <= 0) return;
        const factor = boundsStableStreak >= 8 ? 4 : boundsStableStreak >= 4 ? 2 : 1;
        rec.captureTimer = setTimeout(sampleBoundsAdaptive, base * factor);
        if (typeof rec.captureTimer?.unref === 'function') rec.captureTimer.unref();
      };
      rec.updateSampling = () => {
        if (rec.captureTimer) clearTimeout(rec.captureTimer);
        rec.captureTimer = null;
        rec.boundsImage = null;
        boundsStableStreak = 0;
        // Unfocused editors only need auto-crop previews, not sibling hit tests.
        if (state.editorAutoFitOnly && !autoFit) return;
        const interval = resolveBrowserSampleIntervalMs(state.editorSampleMs, autoFit);
        if (interval > 0) {
          let hash = 0;
          for (const ch of String(clientId)) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
          rec.captureTimer = setTimeout(sampleBoundsAdaptive, interval + (hash % interval));
          if (typeof rec.captureTimer?.unref === 'function') {
            rec.captureTimer.unref();
          }
        }
      };
      rec.updateSampling();
      // Compatibility paint path only: every frame is a full PNG encode
      // + file write + SDK source swap, so cap it at 30 fps even if the
      // layer asks for 60. The native capture path keeps bfps as-is.
      const minIntervalMs = Math.floor(1000 / Math.min(bfps, 30));
      const flushFrame = () => {
        if (checkShuttingDown() || rec.paintInflight || state.browserWindows.get(clientId) !== rec) {
          return;
        }
        if (!rec.pendingImage) return;
        const elapsed = Date.now() - rec.lastPaintAt;
        if (elapsed < minIntervalMs) {
          if (!rec.flushTimer) {
            rec.flushTimer = setTimeout(() => {
              rec.flushTimer = null;
              flushFrame();
            }, minIntervalMs - elapsed);
          }
          return;
        }
        // Backpressure before resize/PNG, not after. While the SDK is busy
        // retain just the most recent frame, never a queue of stale video.
        rec.paintInflight = true;
        serialize(async () => {
          if (checkShuttingDown() || state.browserWindows.get(clientId) !== rec) return;
          const { image, sz, tag } = rec.pendingImage;
          rec.pendingImage = null;
          rec.lastPaintAt = Date.now();
          const frame = sz.width === bw && sz.height === bh ? image : image.resize({ width: bw, height: bh });
          // Dedupe on the raw bitmap hash BEFORE the expensive PNG encode:
          // a static overlay then costs one native hash, not encode+IO+SDK.
          // The color-key spec is part of the dedupe key so a slider
          // change re-keys even a static frame.
          const bitmap = frame.toBitmap();
          const bitmapHash = crypto
            .createHash('sha1')
            .update(bitmap)
            .update(rec.colorKeySpec && !rec.captureKey ? JSON.stringify(rec.colorKeySpec) : '')
            .digest('hex');
          if (bitmapHash === rec.lastBitmapHash) return;
          let png;
          if (rec.colorKeySpec && !rec.captureKey && electron?.nativeImage?.createFromBitmap) {
            // RGB-distance keying on the BGRA bitmap. Only this filter
            // case pays the per-pixel JS loop (paint path is already
            // capped at 30 fps and static frames dedupe above).
            sceneVisual.applyColorKeyToBgra(bitmap, bw, bh, rec.colorKeySpec);
            png = electron.nativeImage
              .createFromBitmap(bitmap, { width: bw, height: bh })
              .toPNG();
          } else {
            png = frame.toPNG();
          }
          if (!png.length || rec.lastPng?.equals(png)) return;
          rec.lastBitmapHash = bitmapHash;
          rec.paintCount += 1;
          if (rec.paintCount <= 5 || rec.paintCount % 100 === 0) {
            logDebug(`${tag} #${rec.paintCount} ${sz.width}x${sz.height} bytes=${png.length}`);
          }
          const targetPath = rec.slot === 0 ? slot0 : slot1;
          await fs.promises.writeFile(targetPath, png);
          await visuals.replaceImageSource(callMediaSdk, rec, targetPath);
          rec.slot = 1 - rec.slot;
          rec.lastPng = png;
          schedulePreviewWrite(png);
        }).catch((err) => {
          if (state.browserWindows.get(clientId) !== rec) return;
          logDebug(`overlay update err=${String(err)}`);
          sendEvent('bridge.warn', { stage: 'browserSource', layerId: clientId, message: String(err) });
        }).finally(() => {
          rec.paintInflight = false;
          if (rec.pendingImage) flushFrame();
        });
      };

      const enqueueImageFrame = (image, tag) => {
        if (
          checkShuttingDown() ||
          !rec.readyToPaint ||
          state.browserWindows.get(clientId) !== rec ||
          !image ||
          image.isEmpty()
        ) {
          return;
        }
        try {
          const sz = image.getSize();
          if (
            !rec.hadNonWhiteFrame &&
            (rec.finishedLoadAt === 0 || Date.now() - rec.finishedLoadAt < 1200)
          ) {
            const bmp = image.toBitmap();
            if (isSolidOpaqueWhiteBgra(bmp, sz.width, sz.height)) {
              logDebug(`${tag} skipped initial solid-white flash ${sz.width}x${sz.height}`);
              return;
            }
          }
          rec.hadNonWhiteFrame = true;
          if (rec.captureTimer) rec.boundsImage = image;
          rec.pendingImage = { image, sz, tag };
          flushFrame();
        } catch (err) {
          logDebug(`enqueueImageFrame err=${String(err)}`);
        }
      };

      // Slider changes update the key spec in place; a static page gets
      // one fresh capture so the new tolerance shows immediately.
      rec.setColorKey = (spec) => {
        if (!spec || typeof spec !== 'object') return;
        rec.colorKeySpec = spec;
        rec.lastBitmapHash = '';
        if (rec.captureKey && !win.isDestroyed()) {
          // The capture-key page owns the keying; slider changes are
          // uniforms there, not a second bitmap key in flushFrame.
          win.webContents
            .executeJavaScript(`window.__ttlSetColorKey && window.__ttlSetColorKey(${JSON.stringify(spec)})`)
            .catch(() => {});
          return;
        }
        if (!rec.native && rec.readyToPaint && !win.isDestroyed() &&
            typeof win.webContents.capturePage === 'function') {
          win.webContents
            .capturePage()
            .then((img) => enqueueImageFrame(img, 'colorKey'))
            .catch(() => {});
        }
      };

      const enablePaintingOnceReady = () => {
        if (
          rec.readyToPaint ||
          checkShuttingDown() ||
          win.isDestroyed() ||
          state.browserWindows.get(clientId) !== rec
        ) {
          return;
        }
        rec.readyToPaint = true;
        if (native) return;
        try {
          win.webContents.startPainting();
        } catch (err) {
          logDebug(`startPainting err=${String(err)}`);
        }
      };

      win.webContents.on('dom-ready', () => {
        logDebug('dom-ready');
        applyCaptureZoom();
        if (!win.isDestroyed()) {
          win.webContents
            .executeJavaScript(buildBrowserVisibilityOverrideScript())
            .then((vis) => {
              if (vis && vis.error) {
                logDebug(`visibility override err=${vis.error}`);
              } else {
                logDebug(
                  `visibility before=${vis && vis.before} after=${vis && vis.after} hasFocus=${vis && vis.hasFocus}`
                );
              }
            })
            .catch((err) => {
              logDebug(`visibility override err=${String(err)}`);
            });
          const baseCssPromise = win.webContents
            .insertCSS(
              'html, body { background: transparent !important; background-color: transparent !important; overflow: hidden !important; }'
            )
            .catch((err) => {
              logDebug(`insertCSS err=${String(err)}`);
            });
          const customCssPromise = customCss
            ? win.webContents.insertCSS(customCss).catch((err) => {
                logDebug(`customCss err=${String(err)}`);
              })
            : Promise.resolve();
          Promise.all([baseCssPromise, customCssPromise]).finally(() => {
            enablePaintingOnceReady();
          });
        }
      });
      win.webContents.on('did-frame-finish-load', (_e, isMainFrame, frameProcessId, frameRoutingId) => {
        if (
          isMainFrame ||
          checkShuttingDown() ||
          win.isDestroyed() ||
          state.browserWindows.get(clientId) !== rec
        ) {
          return;
        }
        try {
          const frame =
            webFrameMain && typeof webFrameMain.fromId === 'function'
              ? webFrameMain.fromId(frameProcessId, frameRoutingId)
              : null;
          if (!frame || frame.isDestroyed()) return;
          const frameUrl = String(frame.url || '');
          if (!frameUrl.startsWith('http://') && !frameUrl.startsWith('https://')) return;
          const safeFrameUrl = redactUrl(frameUrl);
          logDebug(`subframe-finish-load url=${safeFrameUrl}`);
          frame
            .executeJavaScript(buildBrowserVisibilityOverrideScript())
            .then((vis) => {
              if (vis && vis.error) {
                logDebug(`subframe visibility err=${vis.error} url=${safeFrameUrl}`);
              } else {
                logDebug(
                  `subframe visibility before=${vis && vis.before} after=${vis && vis.after} hasFocus=${vis && vis.hasFocus} url=${safeFrameUrl}`
                );
              }
            })
            .catch((err) => {
              logDebug(`subframe visibility err=${String(err)} url=${safeFrameUrl}`);
            });
        } catch (err) {
          logDebug(`did-frame-finish-load err=${String(err)}`);
        }
      });
      win.webContents.on('did-finish-load', () => {
        logDebug(`did-finish-load url=${redactUrl(win.webContents.getURL())}`);
        rec.finishedLoadAt = Date.now();
        applyCaptureZoom();
        rec.noteActivity?.('did-finish-load');
        enablePaintingOnceReady();
        if (checkShuttingDown() || win.isDestroyed() || state.browserWindows.get(clientId) !== rec) {
          return;
        }
        if (rec.readyTimer) {
          clearTimeout(rec.readyTimer);
        }
        // Brief settle after did-finish-load so overlay SPA scripts / WebSockets can connect
        // before the UI marks the Browser Source as ready.
        rec.readyTimer = setTimeout(() => {
          rec.readyTimer = null;
          if (!checkShuttingDown() && !win.isDestroyed() && state.browserWindows.get(clientId) === rec) {
            sendEvent('browser.status', { layerId: clientId, state: 'ready' });
          }
        }, 450);
        if (native) return;
        win.webContents
          .capturePage()
          .then((img) => enqueueImageFrame(img, 'capturePage'))
          .catch((e) => logDebug(`capturePage err=${String(e)}`));
      });
      win.webContents.on('did-fail-load', (_e, code, desc, failedUrl, isMainFrame) => {
        if (code === -3 && isMainFrame !== false) return;
        const safeFailed = redactUrl(failedUrl || validUrl);
        logDebug(`did-fail-load code=${code} desc=${desc} main=${isMainFrame !== false} url=${safeFailed}`);
        if (isMainFrame !== false) {
          if (rec.readyTimer) {
            clearTimeout(rec.readyTimer);
            rec.readyTimer = null;
          }
          sendEvent('browser.status', { layerId: clientId, state: 'error' });
          sendEvent('bridge.warn', {
            stage: 'browserSource',
            layerId: clientId,
            message: 'Browser source failed to load. Check the link and internet connection.',
          });
        }
      });
      if (!native) {
        win.webContents.on('paint', (_evt, _dirty, image) => {
          enqueueImageFrame(image, 'paint');
        });
      }
      sendEvent('browser.status', { layerId: clientId, state: 'loading' });
      win.loadURL(validUrl).catch((e) => logDebug(`loadURL err=${redactInlineUrls(String(e))}`));

    return {
      visualId,
      sourceId: res.sourceId,
      effectiveType: native ? 8 : 5,
      backend: native ? 'ls_browser' : 'ls_image',
      method: native ? 'browser_native' : 'browser',
      windowParam: null,
      matchedLive: true,
      sourceWidth: bw,
      sourceHeight: bh,
      captureWidth: native ? initialCapW : bw,
      captureHeight: native ? initialCapH : bh,
      captureZoom: native ? initialZoom : 1,
      colorKey: Boolean(colorKeySpec),
      uniAttr,
    };
}

  let cameraSessionConfigured = false;
  function ensureCameraCaptureSession() {
    if (cameraSessionConfigured) return;
    const ses = electron?.session?.fromPartition?.(CAMERA_CAPTURE_PARTITION);
    if (!ses) return;
    const isMedia = (perm) => perm === 'media' || perm === 'videoCapture' || perm === 'camera';
    if (typeof ses.setPermissionRequestHandler === 'function') {
      ses.setPermissionRequestHandler((_wc, perm, cb) => cb(isMedia(perm)));
    }
    if (typeof ses.setPermissionCheckHandler === 'function') {
      ses.setPermissionCheckHandler((_wc, perm) => isMedia(perm));
    }
    cameraSessionConfigured = true;
  }

  async function loadLocalCameraCapturePage(win, blurAmount = 0, colorKeySpec = null) {
    const tokenPath = `/cam/${crypto.randomBytes(16).toString('hex')}`;
    const server = http.createServer((req, res) => {
      if (req.method === 'GET' && req.url === tokenPath) {
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Cache-Control': 'no-store',
        });
        res.end(sceneVisual.buildCameraCaptureHtml(blurAmount, colorKeySpec));
      } else {
        res.writeHead(404);
        res.end();
      }
    });
    await new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen(0, '127.0.0.1', resolve);
    });
    const addr = server.address();
    const localUrl = `http://127.0.0.1:${addr.port}${tokenPath}`;
    win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    win.webContents.on('will-navigate', (event, targetUrl) => {
      if (targetUrl !== localUrl) event.preventDefault();
    });
    win.webContents.on('will-redirect', (event, targetUrl) => {
      if (targetUrl !== localUrl) event.preventDefault();
    });
    try {
      await win.loadURL(localUrl);
    } finally {
      try {
        server.close();
      } catch {
        // Ephemeral 127.0.0.1 server already closed.
      }
    }
  }

  // Fallback camera capture through Chromium's Windows Media Foundation / FORMAT_VideoInfo2
  // pipeline for WDM/AVStream virtual cameras (such as Iriun Webcam) that MediaSDK's
  // dshow_visual_source.dll VideoInputPin::CheckMediaType rejects with E_INVALIDARG.
  async function createChromiumCameraVisualLayer(layer, videoDevice, canvasW, canvasH, fps) {
    const clientId = String(layer.id);
    destroyBrowserSource(clientId);
    ensureCameraCaptureSession();

    const reqW = Math.max(160, Math.min(3840, Math.round(Number(layer.sourceWidth) || 1280)));
    const reqH = Math.max(120, Math.min(2160, Math.round(Number(layer.sourceHeight) || 720)));
    const reqFps = Math.max(5, Math.min(60, Math.round(Number(layer.cameraFps) || fps || 30)));
    const captureDll = path.resolve(appDir, '../../capture_service_client.dll');
    const plugin = path.join(appDir, 'electron/sdk/lib/MediaSDK_V2/plugins/browser_visual_source.dll');
    const canUseNative =
      typeof electron?.webContents?.captureServiceName === 'function' &&
      fs.existsSync(captureDll) &&
      fs.existsSync(plugin);
    // Achromatic color key renders through the page's WebGL keying
    // canvas; the window must be transparent or the keyed background
    // comes back as opaque black. Blur wins over keying (see
    // buildCameraCaptureHtml), so only key when blur is off.
    const blurAmount = sceneVisual.layerBackgroundBlurAmount(layer);
    const colorKeySpec = blurAmount > 0 ? null : sceneVisual.layerColorKeySpec(layer);

    const openCamWin = (offscreen) =>
      new BrowserWindow({
        width: reqW,
        height: reqH,
        useContentSize: true,
        show: false,
        enableLargerThanScreen: true,
        skipTaskbar: true,
        frame: false,
        transparent: Boolean(colorKeySpec),
        backgroundColor: colorKeySpec ? '#00000000' : '#000000',
        webPreferences: {
          partition: CAMERA_CAPTURE_PARTITION,
          offscreen,
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
          backgroundThrottling: false,
        },
      });

    let win = openCamWin(!canUseNative);
    let native = false;
    let res = null;
    let uniAttr = null;
    let actualW = reqW;
    let actualH = reqH;

    try {
      try {
        win.webContents.setBackgroundThrottling(false);
      } catch {
        // Ignore if unsupported in test doubles.
      }
      await loadLocalCameraCapturePage(win, blurAmount, colorKeySpec);
      const mediaDevs = await win.webContents.executeJavaScript('window.__ttlEnumerateCams()');
      const matched = sceneVisual.matchChromiumVideoInputDevice(videoDevice, mediaDevs);
      if (!matched) {
        throw new Error(sceneVisual.describeChromiumCameraError('NotFoundError', videoDevice?.name || layer.name));
      }
      const started = await win.webContents.executeJavaScript(
        `window.__ttlStartCam(${JSON.stringify(matched.deviceId)}, ${reqW}, ${reqH}, ${reqFps})`
      );
      if (!started?.ok) {
        throw new Error(sceneVisual.describeChromiumCameraError(started?.name, videoDevice?.name || layer.name));
      }
      actualW = Math.max(16, Math.min(3840, Math.round(Number(started.width) || reqW)));
      actualH = Math.max(16, Math.min(2160, Math.round(Number(started.height) || reqH)));
      win.setContentSize(actualW, actualH);

      if (canUseNative) {
        try {
          const token = electron.webContents.captureServiceName();
          if (!token || typeof win.webContents.startCapture !== 'function') {
            throw new Error('Capture service unavailable');
          }
          uniAttr = buildVisualUniAttrFromLayer(
            { ...layer, sourceWidth: actualW, sourceHeight: actualH },
            canvasW,
            canvasH,
            fps,
            8
          );
          res = await callMediaSdk('ls_browser.Create', {
            visualUniAttr: uniAttr,
            createParam: { token, captureDll, deviceId: win.webContents.id },
          });
          if (!res?.visualId || res.visualId === '0') {
            throw new Error('No camera capture visual');
          }
          await bindCaptureService(Number(state.mediaServerPid));
          const capMaxW = Math.min(3840, Math.max(actualW, reqW, 1920));
          const capMaxH = Math.min(2160, Math.max(actualH, reqH, 1920));
          win.webContents.startCapture({
            width: capMaxW,
            height: capMaxH,
            pixel_format: 'ARGB',
            resolution_change_policy: 'ANY_WITHIN_LIMIT',
            audio: false,
            sample_rate: 8000,
            frames_per_buffer: 1024,
            buffer_type: 'SharedMemory',
            frame_rate: reqFps,
          });
          native = true;
        } catch {
          if (res?.visualId && res.visualId !== '0') {
            await callMediaSdk('ls_visual.Remove', { visualIds: [res.visualId] }).catch(() => {});
          }
          res = null;
        }
      }

      let slot0 = '';
      let slot1 = '';
      if (!native) {
        if (canUseNative) {
          // Switch from non-offscreen window to offscreen paint window for compatibility fallback.
          try {
            await win.webContents.executeJavaScript('window.__ttlStopCam && window.__ttlStopCam()');
          } catch {
            // Best-effort track teardown before switching window mode.
          }
          win.destroy();
          win = openCamWin(true);
          try {
            win.webContents.setBackgroundThrottling(false);
          } catch {
            // Ignore if unsupported in test doubles.
          }
          await loadLocalCameraCapturePage(win, blurAmount, colorKeySpec);
          const startedCompat = await win.webContents.executeJavaScript(
            `window.__ttlStartCam(${JSON.stringify(matched.deviceId)}, ${reqW}, ${reqH}, ${reqFps})`
          );
          if (!startedCompat?.ok) {
            throw new Error(
              sceneVisual.describeChromiumCameraError(startedCompat?.name, videoDevice?.name || layer.name)
            );
          }
          actualW = Math.max(16, Math.min(3840, Math.round(Number(startedCompat.width) || reqW)));
          actualH = Math.max(16, Math.min(2160, Math.round(Number(startedCompat.height) || reqH)));
          win.setContentSize(actualW, actualH);
        }
        win.webContents.setFrameRate(reqFps);
        const frameDir = path.join(userDataDir, 'browser_frames');
        fs.mkdirSync(frameDir, { recursive: true });
        const safeId = sanitizeBrowserLayerId(clientId);
        slot0 = path.join(frameDir, `browser_${safeId}_0.png`);
        slot1 = path.join(frameDir, `browser_${safeId}_1.png`);
        fs.writeFileSync(slot0, TRANSPARENT_1X1_PNG);
        uniAttr = buildVisualUniAttrFromLayer(
          { ...layer, sourceWidth: actualW, sourceHeight: actualH },
          canvasW,
          canvasH,
          fps,
          5
        );
        res = await callMediaSdk('ls_image.Create', {
          visualUniAttr: uniAttr,
          createParam: { materialParam: { path: slot0, size: { x: actualW, y: actualH }, loop: true } },
        });
        if (!res?.visualId || res.visualId === '0') {
          throw new Error('Could not open camera visual');
        }
      }

      const rec = {
        win,
        native,
        isCamera: true,
        visualId: res.visualId,
        sourceId: res.sourceId,
        slot: 1,
        paintInflight: false,
        pendingImage: null,
        flushTimer: null,
        previewTimer: null,
        captureTimer: null,
        readyTimer: null,
        colorKey: Boolean(colorKeySpec),
        colorKeySpec: colorKeySpec || null,
        setColorKey: (spec) => {
          if (!spec || typeof spec !== 'object' || win.isDestroyed()) return;
          rec.colorKeySpec = spec;
          win.webContents
            .executeJavaScript(`window.__ttlSetColorKey && window.__ttlSetColorKey(${JSON.stringify(spec)})`)
            .catch(() => {});
        },
        setAutoFit: () => {},
        updateSampling: () => {},
        logDebug: () => {},
      };
      state.browserWindows.set(clientId, rec);

      win.webContents.on('console-message', (...args) => {
        const c = normalizeConsoleMessageArgs(...args);
        if (!c.message || !c.message.startsWith(sceneVisual.CAMERA_RESIZE_PREFIX)) return;
        const dims = c.message.slice(sceneVisual.CAMERA_RESIZE_PREFIX.length).split('x');
        const nw = Math.round(Number(dims[0]) || 0);
        const nh = Math.round(Number(dims[1]) || 0);
        if (nw < 16 || nh < 16 || state.browserWindows.get(clientId) !== rec || win.isDestroyed()) {
          return;
        }
        win.setContentSize(nw, nh);
        const vEntry = state.visualLayerMap?.get?.(clientId);
        if (vEntry && vEntry.visualId === rec.visualId && (vEntry.sourceWidth !== nw || vEntry.sourceHeight !== nh)) {
          vEntry.sourceWidth = nw;
          vEntry.sourceHeight = nh;
          const cw = Number(state.canvasWidth) || canvasW;
          const ch = Number(state.canvasHeight) || canvasH;
          const cfps = Number(state.canvasFps) || fps;
          const nextAttr = buildVisualUniAttrFromLayer(
            { ...vEntry.layer, sourceWidth: nw, sourceHeight: nh },
            cw,
            ch,
            cfps,
            native ? 8 : 5
          );
          callMediaSdk('ls_visual.SetVisualUniAttr', {
            visualId: rec.visualId,
            visualUniAttr: nextAttr,
          }, 2500).catch(() => {});
          sendEvent('mediasdk.layerUpdated', {
            id: clientId,
            sourceWidth: nw,
            sourceHeight: nh,
            method: 'camera_mf',
          });
        }
      });

      if (!native) {
        // Compatibility paint path: full-frame PNG encode per frame, so
        // cap at 30 fps (native capture keeps reqFps) and skip the
        // encode entirely while a 64px thumbnail says the picture is
        // static, with a 1s heartbeat so tiny changes still land.
        const minIntervalMs = Math.max(33, Math.round(1000 / Math.min(reqFps, 30)));
        let lastFlushAt = 0;
        let lastCamThumbHash = '';
        let lastCamSentAt = 0;
        const flushCamFrame = () => {
          if (checkShuttingDown() || rec.paintInflight || !rec.pendingImage || state.browserWindows.get(clientId) !== rec) {
            return;
          }
          const img = rec.pendingImage;
          rec.pendingImage = null;
          lastFlushAt = Date.now();
          try {
            const thumb = img.resize({ width: 64, height: 36, quality: 'good' });
            const thumbHash = crypto
              .createHash('sha1')
              .update(thumb.toBitmap())
              .digest('hex');
            if (thumbHash === lastCamThumbHash && lastFlushAt - lastCamSentAt < 1000) {
              if (rec.pendingImage) flushCamFrame();
              return;
            }
            lastCamThumbHash = thumbHash;
          } catch {
            // Thumbnail probe is best-effort; fall through to encode.
          }
          rec.paintInflight = true;
          lastCamSentAt = lastFlushAt;
          const png = img.toPNG();
          const targetSlot = rec.slot === 0 ? slot0 : slot1;
          rec.slot = rec.slot === 0 ? 1 : 0;
          fs.promises
            .writeFile(targetSlot, png)
            .then(() =>
              serialize(() => {
                if (checkShuttingDown() || state.browserWindows.get(clientId) !== rec) return;
                const target = state.visualLayerMap.get(clientId) ?? rec;
                return visuals.replaceImageSource(callMediaSdk, target, targetSlot);
              })
            )
            .catch(() => {})
            .finally(() => {
              rec.paintInflight = false;
              if (rec.pendingImage && state.browserWindows.get(clientId) === rec) {
                const wait = Math.max(0, minIntervalMs - (Date.now() - lastFlushAt));
                rec.flushTimer = setTimeout(() => {
                  rec.flushTimer = null;
                  flushCamFrame();
                }, wait);
              }
            });
        };
        win.webContents.on('paint', (_evt, _dirty, image) => {
          if (!image || image.isEmpty() || state.browserWindows.get(clientId) !== rec) return;
          rec.pendingImage = image;
          if (!rec.paintInflight && !rec.flushTimer) {
            const wait = Math.max(0, minIntervalMs - (Date.now() - lastFlushAt));
            if (wait === 0) flushCamFrame();
            else {
              rec.flushTimer = setTimeout(() => {
                rec.flushTimer = null;
                flushCamFrame();
              }, wait);
            }
          }
        });
      }

      return {
        visualId: res.visualId,
        sourceId: res.sourceId,
        effectiveType: native ? 8 : 5,
        backend: native ? 'ls_browser' : 'ls_image',
        method: 'camera_mf',
        windowParam: null,
        matchedLive: true,
        sourceWidth: actualW,
        sourceHeight: actualH,
        colorKey: Boolean(colorKeySpec),
        uniAttr,
      };
    } catch (err) {
      try {
        if (win && !win.isDestroyed()) {
          win.webContents
            .executeJavaScript('window.__ttlStopCam && window.__ttlStopCam()')
            .catch(() => {});
          win.destroy();
        }
      } catch {
        // Best-effort cleanup when camera initialization fails.
      }
      throw err;
    }
  }

  // Achromatic color-key media/image layer: the local file plays in a
  // transparent Chromium window whose WebGL canvas keys the selected
  // black/white/gray background to real alpha by RGB distance, then
  // feeds LIVE output through the same native capture (ls_browser) or
  // paint-PNG (ls_image) paths as browser/camera sources. The file is
  // served over a tokenized 127.0.0.1 URL with Range support (video
  // seeking/looping needs it); the server lives as long as the layer.
  // Audio does not ride this path (capture is video-only and the page
  // is muted so it never plays on the host speakers).
  async function createChromiumColorKeyVisualLayer(layer, filePath, isVideo, canvasW, canvasH, fps) {
    const spec = sceneVisual.layerColorKeySpec(layer);
    if (!spec) throw new Error('No achromatic color key on layer');
    const clientId = String(layer.id);
    destroyBrowserSource(clientId);

    // Geometry must match the un-keyed Window Capture: the real window
    // size, not the layer's (possibly stale/cropped) source size, or
    // the keying canvas stretches/shifts the picture. Cap proportionally.
    let winW = Math.max(16, Math.round(Number(want?.windowSize?.x) || Number(layer.sourceWidth) || 1280));
    let winH = Math.max(16, Math.round(Number(want?.windowSize?.y) || Number(layer.sourceHeight) || 720));
    const capScale = Math.min(1, 3840 / winW, 2160 / winH);
    winW = Math.max(16, Math.round(winW * capScale));
    winH = Math.max(16, Math.round(winH * capScale));
    const reqFps = Math.max(5, Math.min(60, Math.round(Number(layer.cameraFps) || fps || 30)));
    const animated = !isVideo && /\.gif$/i.test(String(filePath || ''));
    const captureDll = path.resolve(appDir, '../../capture_service_client.dll');
    const plugin = path.join(appDir, 'electron/sdk/lib/MediaSDK_V2/plugins/browser_visual_source.dll');
    const canUseNative =
      typeof electron?.webContents?.captureServiceName === 'function' &&
      fs.existsSync(captureDll) &&
      fs.existsSync(plugin);

    const token = crypto.randomBytes(16).toString('hex');
    const pagePath = `/key/${token}`;
    const mediaPath = `/key-media/${token}`;
    const MIME = {
      '.mp4': 'video/mp4', '.m4v': 'video/mp4', '.webm': 'video/webm',
      '.mov': 'video/quicktime', '.mkv': 'video/x-matroska',
      '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg',
      '.gif': 'image/gif', '.webp': 'image/webp', '.bmp': 'image/bmp',
    };
    const mime = MIME[path.extname(String(filePath || '')).toLowerCase()] ||
      (isVideo ? 'video/mp4' : 'image/png');
    const server = http.createServer((req, res) => {
      if (req.method !== 'GET') {
        res.writeHead(404);
        res.end();
        return;
      }
      if (req.url === pagePath) {
        res.writeHead(200, {
          'Content-Type': 'text/html; charset=utf-8',
          'Cache-Control': 'no-store',
        });
        res.end(sceneVisual.buildColorKeyMediaHtml(spec, {
          mediaUrl: mediaPath,
          isVideo,
          animated,
          loop: layer.mediaLoop !== false,
        }));
        return;
      }
      if (req.url === mediaPath) {
        let size = 0;
        try {
          size = fs.statSync(filePath).size;
        } catch {
          res.writeHead(404);
          res.end();
          return;
        }
        const range = /^bytes=(\d*)-(\d*)$/.exec(String(req.headers.range || ''));
        if (range && (range[1] || range[2])) {
          let start = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
          let end = range[1] && range[2] ? Number(range[2]) : size - 1;
          start = Math.max(0, Math.min(start, size - 1));
          end = Math.max(start, Math.min(end, size - 1));
          res.writeHead(206, {
            'Content-Type': mime,
            'Content-Range': `bytes ${start}-${end}/${size}`,
            'Accept-Ranges': 'bytes',
            'Content-Length': end - start + 1,
            'Cache-Control': 'no-store',
          });
          fs.createReadStream(filePath, { start, end }).pipe(res);
        } else {
          res.writeHead(200, {
            'Content-Type': mime,
            'Accept-Ranges': 'bytes',
            'Content-Length': size,
            'Cache-Control': 'no-store',
          });
          fs.createReadStream(filePath).pipe(res);
        }
        return;
      }
      res.writeHead(404);
      res.end();
    });
    await new Promise((resolve, reject) => {
      server.once('error', reject);
      server.listen(0, '127.0.0.1', resolve);
    });
    const localUrl = `http://127.0.0.1:${server.address().port}${pagePath}`;

    const openKeyWin = (offscreen) =>
      new BrowserWindow({
        width: winW,
        height: winH,
        useContentSize: true,
        show: false,
        enableLargerThanScreen: true,
        skipTaskbar: true,
        frame: false,
        transparent: true,
        backgroundColor: '#00000000',
        webPreferences: {
          partition: CAMERA_CAPTURE_PARTITION,
          offscreen,
          contextIsolation: true,
          nodeIntegration: false,
          sandbox: true,
          backgroundThrottling: false,
        },
      });

    let win = openKeyWin(!canUseNative);
    let native = false;
    let res = null;
    let uniAttr = null;
    try {
      try {
        win.webContents.setBackgroundThrottling(false);
      } catch {
        // Ignore if unsupported in test doubles.
      }
      win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      win.webContents.on('will-navigate', (event, targetUrl) => {
        if (targetUrl !== localUrl) event.preventDefault();
      });
      win.webContents.on('will-redirect', (event, targetUrl) => {
        if (targetUrl !== localUrl) event.preventDefault();
      });
      await win.loadURL(localUrl);
      const ready = await Promise.race([
        win.webContents.executeJavaScript('window.__ttlWaitReady()'),
        new Promise((resolve) => setTimeout(() => resolve({ ok: false, error: 'media load timeout' }), 8000)),
      ]);
      if (!ready?.ok) {
        throw new Error(
          `Color-key ${isVideo ? 'video' : 'image'} could not be decoded by the keying renderer (${ready?.error || 'unknown error'}).`
        );
      }

      if (canUseNative) {
        try {
          const captureToken = electron.webContents.captureServiceName();
          if (!captureToken || typeof win.webContents.startCapture !== 'function') {
            throw new Error('Capture service unavailable');
          }
          uniAttr = buildVisualUniAttrFromLayer(
            { ...layer, sourceWidth: winW, sourceHeight: winH },
            canvasW,
            canvasH,
            fps,
            8
          );
          res = await callMediaSdk('ls_browser.Create', {
            visualUniAttr: uniAttr,
            createParam: { token: captureToken, captureDll, deviceId: win.webContents.id },
          });
          if (!res?.visualId || res.visualId === '0') {
            throw new Error('No color-key capture visual');
          }
          await bindCaptureService(Number(state.mediaServerPid));
          win.webContents.startCapture({
            width: winW,
            height: winH,
            pixel_format: 'ARGB',
            resolution_change_policy: 'ANY_WITHIN_LIMIT',
            audio: false,
            sample_rate: 8000,
            frames_per_buffer: 1024,
            buffer_type: 'SharedMemory',
            frame_rate: reqFps,
          });
          native = true;
        } catch {
          if (res?.visualId && res.visualId !== '0') {
            await callMediaSdk('ls_visual.Remove', { visualIds: [res.visualId] }).catch(() => {});
          }
          res = null;
        }
      }

      let slot0 = '';
      let slot1 = '';
      if (!native) {
        if (canUseNative) {
          // Native capture failed after a non-offscreen window was
          // opened; rebuild offscreen for the paint path and reload.
          win.destroy();
          win = openKeyWin(true);
          try {
            win.webContents.setBackgroundThrottling(false);
          } catch {
            // Ignore if unsupported in test doubles.
          }
          win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
          await win.loadURL(localUrl);
          const readyCompat = await Promise.race([
            win.webContents.executeJavaScript('window.__ttlWaitReady()'),
            new Promise((resolve) => setTimeout(() => resolve({ ok: false, error: 'media load timeout' }), 8000)),
          ]);
          if (!readyCompat?.ok) {
            throw new Error('Color-key media could not be decoded by the keying renderer.');
          }
        }
        win.webContents.setFrameRate(reqFps);
        const frameDir = path.join(userDataDir, 'browser_frames');
        fs.mkdirSync(frameDir, { recursive: true });
        const safeId = sanitizeBrowserLayerId(clientId);
        slot0 = path.join(frameDir, `browser_${safeId}_0.png`);
        slot1 = path.join(frameDir, `browser_${safeId}_1.png`);
        fs.writeFileSync(slot0, TRANSPARENT_1X1_PNG);
        uniAttr = buildVisualUniAttrFromLayer(
          { ...layer, sourceWidth: winW, sourceHeight: winH },
          canvasW,
          canvasH,
          fps,
          5
        );
        res = await callMediaSdk('ls_image.Create', {
          visualUniAttr: uniAttr,
          createParam: { materialParam: { path: slot0, size: { x: winW, y: winH }, loop: true } },
        });
        if (!res?.visualId || res.visualId === '0') {
          throw new Error('Could not open color-key visual');
        }
      }

      const rec = {
        win,
        native,
        isCamera: false,
        visualId: res.visualId,
        sourceId: res.sourceId,
        slot: 1,
        paintInflight: false,
        pendingImage: null,
        flushTimer: null,
        previewTimer: null,
        captureTimer: null,
        readyTimer: null,
        colorKey: true,
        colorKeySpec: spec,
        closeServer: () => {
          try {
            server.close();
          } catch {
            // Already closed.
          }
        },
        setColorKey: (next) => {
          if (!next || typeof next !== 'object' || win.isDestroyed()) return;
          rec.colorKeySpec = next;
          win.webContents
            .executeJavaScript(`window.__ttlSetColorKey && window.__ttlSetColorKey(${JSON.stringify(next)})`)
            .catch(() => {});
        },
        setAutoFit: () => {},
        updateSampling: () => {},
        logDebug: () => {},
      };
      state.browserWindows.set(clientId, rec);

      if (!native) {
        // Paint path: full-frame PNG per frame, capped at 30 fps with
        // the same static-frame dedupe as the camera compatibility path.
        const minIntervalMs = Math.max(33, Math.round(1000 / Math.min(reqFps, 30)));
        let lastFlushAt = 0;
        let lastThumbHash = '';
        let lastSentAt = 0;
        const flushKeyFrame = () => {
          if (checkShuttingDown() || rec.paintInflight || !rec.pendingImage || state.browserWindows.get(clientId) !== rec) {
            return;
          }
          const img = rec.pendingImage;
          rec.pendingImage = null;
          lastFlushAt = Date.now();
          try {
            const thumb = img.resize({ width: 64, height: 36, quality: 'good' });
            const thumbHash = crypto.createHash('sha1').update(thumb.toBitmap()).digest('hex');
            if (thumbHash === lastThumbHash && lastFlushAt - lastSentAt < 1000) {
              if (rec.pendingImage) flushKeyFrame();
              return;
            }
            lastThumbHash = thumbHash;
          } catch {
            // Thumbnail probe is best-effort; fall through to encode.
          }
          rec.paintInflight = true;
          lastSentAt = lastFlushAt;
          const png = img.toPNG();
          const targetSlot = rec.slot === 0 ? slot0 : slot1;
          rec.slot = rec.slot === 0 ? 1 : 0;
          fs.promises
            .writeFile(targetSlot, png)
            .then(() =>
              serialize(() => {
                if (checkShuttingDown() || state.browserWindows.get(clientId) !== rec) return;
                const target = state.visualLayerMap.get(clientId) ?? rec;
                return visuals.replaceImageSource(callMediaSdk, target, targetSlot);
              })
            )
            .catch(() => {})
            .finally(() => {
              rec.paintInflight = false;
              if (rec.pendingImage && state.browserWindows.get(clientId) === rec) {
                const wait = Math.max(0, minIntervalMs - (Date.now() - lastFlushAt));
                rec.flushTimer = setTimeout(() => {
                  rec.flushTimer = null;
                  flushKeyFrame();
                }, wait);
              }
            });
        };
        win.webContents.on('paint', (_evt, _dirty, image) => {
          if (!image || image.isEmpty() || state.browserWindows.get(clientId) !== rec) return;
          rec.pendingImage = image;
          if (!rec.paintInflight && !rec.flushTimer) {
            const wait = Math.max(0, minIntervalMs - (Date.now() - lastFlushAt));
            if (wait === 0) flushKeyFrame();
            else {
              rec.flushTimer = setTimeout(() => {
                rec.flushTimer = null;
                flushKeyFrame();
              }, wait);
            }
          }
        });
        try {
          win.webContents.startPainting();
        } catch {
          // Paint events still arrive on some Electron builds.
        }
        if (typeof win.webContents.capturePage === 'function') {
          win.webContents
            .capturePage()
            .then((img) => {
              if (img && !img.isEmpty() && state.browserWindows.get(clientId) === rec) {
                rec.pendingImage = img;
                flushKeyFrame();
              }
            })
            .catch(() => {});
        }
      }

      return {
        visualId: res.visualId,
        sourceId: res.sourceId,
        effectiveType: native ? 8 : 5,
        backend: native ? 'ls_browser' : 'ls_image',
        method: isVideo ? 'media_color_key' : 'image_color_key',
        windowParam: null,
        matchedLive: true,
        audioOnly: false,
        sourceWidth: winW,
        sourceHeight: winH,
        captureWidth: winW,
        captureHeight: winH,
        colorKey: true,
        uniAttr,
      };
    } catch (err) {
      try {
        server.close();
      } catch {
        // Already closed.
      }
      try {
        if (win && !win.isDestroyed()) win.destroy();
      } catch {
        // Best-effort cleanup when color-key creation fails.
      }
      throw err;
    }
  }

  // Window/game/monitor capture with any-color chroma key: capture the
  // native window/screen through Chromium desktopCapturer and key it in
  // the WebGL page (RGB distance), since MediaSDK chroma on native
  // capture textures left green/white/gray/blue backgrounds up.
  async function createChromiumCaptureKeyVisualLayer(layer, want, canvasW, canvasH, fps) {
    const spec = sceneVisual.layerChromaKeySpec(layer);
    if (!spec) throw new Error('No chroma key on layer');
    const dc = electron?.desktopCapturer;
    if (!dc?.getSources) throw new Error('Desktop capture unavailable for chroma key');
    const types = want?.screen ? ['screen'] : ['window'];
    const sources = await dc.getSources({ types, thumbnailSize: { width: 0, height: 0 }, fetchWindowIcons: false });
    const source = sceneVisual.matchDesktopCaptureSource(sources, want || {});
    if (!source?.id) throw new Error('Chroma key capture target not found. Reselect the window/display in Properties.');
    // Cap capture+keying to the layer's on-canvas display size (see
    // computeCaptureKeySize): full-window frames pinned CPU at 100%.
    const keySize = sceneVisual.computeCaptureKeySize(
      layer.sourceWidth, layer.sourceHeight, layer.width, layer.height);
    const winW = keySize.width;
    const winH = keySize.height;
    const keyFps = Math.max(5, Math.min(30, Math.round(Number(fps) || 30)));
    const tokenPath = `/capkey/${crypto.randomBytes(16).toString('hex')}`;
    const server = http.createServer((req, res) => {
      if (req.method === 'GET' && req.url === tokenPath) {
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' });
        res.end(sceneVisual.buildCaptureKeyHtml(spec, source.id, winW, winH, keyFps));
      } else { res.writeHead(404); res.end(); }
    });
    await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
    const localUrl = `http://127.0.0.1:${server.address().port}${tokenPath}`;
    try {
      const created = await createBrowserVisualLayer(
        layer,
        { url: localUrl, captureKey: true, muted: true, captureKeySize: { width: winW, height: winH } }, canvasW, canvasH, keyFps);
      const rec = state.browserWindows.get(String(layer.id));
      if (rec) rec.closeServer = () => { try { server.close(); } catch {} };
      return { ...created, method: 'capture_chroma_key', colorKey: true, matchedLive: true,
        sourceWidth: winW, sourceHeight: winH, captureWidth: winW, captureHeight: winH };
    } catch (err) { try { server.close(); } catch {} throw err; }
  }

  return {
    destroyBrowserSource,
    destroyAllBrowserSources,
    createBrowserVisualLayer,
    createChromiumCameraVisualLayer,
    createChromiumColorKeyVisualLayer,
    createChromiumCaptureKeyVisualLayer,
  };
}

createBrowserSourceRuntime.AUTO_FIT_PREVIEW_REFRESH_MS = AUTO_FIT_PREVIEW_REFRESH_MS;
createBrowserSourceRuntime.PREVIEW_RENAME_RETRY_DELAY_MS = PREVIEW_RENAME_RETRY_DELAY_MS;
createBrowserSourceRuntime.PREVIEW_WRITE_ERR_LOG_INTERVAL_MS = PREVIEW_WRITE_ERR_LOG_INTERVAL_MS;
createBrowserSourceRuntime.CONSOLE_LOG_WINDOW_MS = CONSOLE_LOG_WINDOW_MS;
createBrowserSourceRuntime.CONSOLE_LOG_MAX_PER_WINDOW = CONSOLE_LOG_MAX_PER_WINDOW;
createBrowserSourceRuntime.BROWSER_CAPTURE_SCALE_THRESHOLD = BROWSER_CAPTURE_SCALE_THRESHOLD;
createBrowserSourceRuntime.BROWSER_CAPTURE_SUPERSAMPLE = BROWSER_CAPTURE_SUPERSAMPLE;
createBrowserSourceRuntime.BROWSER_CAPTURE_MIN_ZOOM = BROWSER_CAPTURE_MIN_ZOOM;
createBrowserSourceRuntime.BROWSER_CAPTURE_MIN_DIM = BROWSER_CAPTURE_MIN_DIM;
createBrowserSourceRuntime.BROWSER_CAPTURE_RESCALE_GROW_RATIO = BROWSER_CAPTURE_RESCALE_GROW_RATIO;
createBrowserSourceRuntime.BROWSER_CAPTURE_RESCALE_SHRINK_RATIO = BROWSER_CAPTURE_RESCALE_SHRINK_RATIO;
createBrowserSourceRuntime.BROWSER_IDLE_CHECK_INTERVAL_MS = BROWSER_IDLE_CHECK_INTERVAL_MS;
createBrowserSourceRuntime.BROWSER_IDLE_TIMEOUT_MS = BROWSER_IDLE_TIMEOUT_MS;
createBrowserSourceRuntime.BROWSER_ACTIVITY_IPC_CHANNEL = BROWSER_ACTIVITY_IPC_CHANNEL;
createBrowserSourceRuntime.resolveBrowserSampleIntervalMs = resolveBrowserSampleIntervalMs;
createBrowserSourceRuntime.shouldWriteAutoFitPreview = shouldWriteAutoFitPreview;
createBrowserSourceRuntime.isRetryableRenameError = isRetryableRenameError;
createBrowserSourceRuntime.computeEffectiveBrowserCaptureSize = computeEffectiveBrowserCaptureSize;
createBrowserSourceRuntime.shouldRescaleBrowserCapture = shouldRescaleBrowserCapture;
createBrowserSourceRuntime.isTransparentBrowserBounds = isTransparentBrowserBounds;
createBrowserSourceRuntime.shouldPauseIdleBrowserCapture = shouldPauseIdleBrowserCapture;
createBrowserSourceRuntime.browserCaptureRoute = browserCaptureRoute;

module.exports = createBrowserSourceRuntime;
