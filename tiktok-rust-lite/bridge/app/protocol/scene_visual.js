'use strict';

const {
  clampFinite,
  normalizeExeBasename,
  normalizeHwndKey,
  parsePositivePid,
} = require('./stream_audio.js');

const DESKTOP_WGC_EXE_SET = new Set([
  'scrcpy.exe',
  'scrcpy',
  'msedgewebview2.exe',
  'msedge.exe',
  'chrome.exe',
  'firefox.exe',
  'brave.exe',
  'opera.exe',
  'vivaldi.exe',
  'arc.exe',
  'iexplore.exe',
  'antigravity.exe',
  'code.exe',
  'code - insiders.exe',
  'cursor.exe',
  'windsurf.exe',
  'zed.exe',
  'devenv.exe',
  'electron.exe',
  'discord.exe',
  'discordptb.exe',
  'discordcanary.exe',
  'slack.exe',
  'teams.exe',
  'ms-teams.exe',
  'whatsapp.exe',
  'telegram.exe',
  'zoom.exe',
  'skype.exe',
  'spotify.exe',
  'obs64.exe',
  'obs32.exe',
  'tiktok live studio.exe',
  'tiktok-rust-lite.exe',
  'tiktok-studio-lite.exe',
  'applicationframehost.exe',
  'explorer.exe',
  'notepad.exe',
  'windowsterminal.exe',
  'powershell.exe',
  'pwsh.exe',
  'cmd.exe',
  'taskmgr.exe',
  'systemsettings.exe',
]);

const DESKTOP_WGC_CLASS_SET = new Set([
  'Chrome_WidgetWin_0',
  'Chrome_WidgetWin_1',
  'Chrome_RenderWidgetHostHWND',
  'CabinetWClass',
  'CASCADIA_HOSTING_WINDOW_CLASS',
  'MozillaWindowClass',
]);

// UWP window classes: only force WGC when hosted by ApplicationFrameHost.exe (or desktop shell/unknown exe),
// NOT when executeName identifies a real UWP game such as Minecraft.Windows.exe (game_visual_source.dll
// explicitly unwraps ApplicationFrameWindow to hook UWP DX11/DX12 swapchains, with 3s fallback to WGC).
const UWP_HOST_CLASS_SET = new Set(['ApplicationFrameWindow', 'Windows.UI.Core.CoreWindow']);

// Riot Vanguard kernel anti-cheat blocks third-party DXGI hook DLL injection (game_detour.dat)
// and displays a system tray warning notification; route directly to zero-injection WGC.
const ANTICHEAT_WGC_EXE_SET = new Set([
  'valorant-win64-shipping.exe',
  'valorant.exe',
  'league of legends.exe',
]);

function shouldCaptureGameViaWindowWgc(layer) {
  if (!layer || typeof layer !== 'object') return false;
  if (Boolean(layer.forbidGameInject)) return true;

  const payload = layer.payload && typeof layer.payload === 'object' ? layer.payload : {};
  const exeBase = normalizeExeBasename(layer.executeName || payload.executeName);
  if (exeBase && (DESKTOP_WGC_EXE_SET.has(exeBase) || ANTICHEAT_WGC_EXE_SET.has(exeBase))) {
    return true;
  }

  const cls = String(layer.className || payload.className || '').trim();
  if (cls && (DESKTOP_WGC_CLASS_SET.has(cls) || /^Chrome_WidgetWin_\d+$/i.test(cls))) {
    return true;
  }

  if (cls && UWP_HOST_CLASS_SET.has(cls) && (!exeBase || exeBase === 'applicationframehost.exe')) {
    return true;
  }

  return false;
}

// Provenance: MediaSDK_Server.exe 1.41.2 0x140253e50 / 0x140253f70 (SourceMgr::ApplyGameWindowClientClip)
// Computes pixel insets from DWMWA_EXTENDED_FRAME_BOUNDS (or GetWindowRect) to the client area.
function computeWindowClientCrop(frameRect, clientScreenRect, isRtl = false) {
  const invalid = {
    valid: false,
    frameWidth: 0,
    frameHeight: 0,
    clientWidth: 0,
    clientHeight: 0,
    insetLeft: 0,
    insetTop: 0,
    insetRight: 0,
    insetBottom: 0,
  };
  if (!frameRect || !clientScreenRect) return invalid;

  const fL = Number(frameRect.left);
  const fT = Number(frameRect.top);
  const fR = Number(frameRect.right);
  const fB = Number(frameRect.bottom);
  const cL = Number(clientScreenRect.left);
  const cT = Number(clientScreenRect.top);
  const cR = Number(clientScreenRect.right);
  const cB = Number(clientScreenRect.bottom);
  if (![fL, fT, fR, fB, cL, cT, cR, cB].every(Number.isFinite)) {
    return invalid;
  }

  const frameWidth = Math.round(fR - fL);
  const frameHeight = Math.round(fB - fT);
  if (frameWidth <= 0 || frameHeight <= 0) return invalid;

  const rawLeft = Math.max(0, Math.round(cL - fL));
  const rawTop = Math.max(0, Math.round(cT - fT));
  const rawRight = Math.max(0, Math.round(fR - cR));
  const rawBottom = Math.max(0, Math.round(fB - cB));

  const insetLeft = isRtl ? rawRight : rawLeft;
  const insetRight = isRtl ? rawLeft : rawRight;
  const insetTop = rawTop;
  const insetBottom = rawBottom;

  if (insetLeft + insetRight >= frameWidth || insetTop + insetBottom >= frameHeight) {
    return invalid;
  }

  return {
    valid: true,
    frameWidth,
    frameHeight,
    clientWidth: frameWidth - insetLeft - insetRight,
    clientHeight: frameHeight - insetTop - insetBottom,
    insetLeft,
    insetTop,
    insetRight,
    insetBottom,
  };
}

function selectWindowClientCropForCapturedSize(dwmCrop, winCrop, capturedW = 0, capturedH = 0) {
  const validDwm = dwmCrop && dwmCrop.valid ? dwmCrop : null;
  const validWin = winCrop && winCrop.valid ? winCrop : null;
  const base = validDwm || validWin;
  if (!base) return null;

  const capW = Math.round(Number(capturedW) || 0);
  const capH = Math.round(Number(capturedH) || 0);
  if (capW <= 0 || capH <= 0) {
    return base;
  }

  // If the capture backend already delivered a client-only texture (no titlebar/borders),
  // avoid double-cropping real content.
  const hasVisibleFrame =
    base.insetLeft > 4 || base.insetTop > 4 || base.insetRight > 4 || base.insetBottom > 4;
  if (
    hasVisibleFrame &&
    Math.abs(capW - base.clientWidth) <= 2 &&
    Math.abs(capH - base.clientHeight) <= 2
  ) {
    return {
      valid: true,
      frameWidth: capW,
      frameHeight: capH,
      clientWidth: capW,
      clientHeight: capH,
      insetLeft: 0,
      insetTop: 0,
      insetRight: 0,
      insetBottom: 0,
    };
  }

  if (validDwm && validWin) {
    const dwmDist = Math.abs(validDwm.frameWidth - capW) + Math.abs(validDwm.frameHeight - capH);
    const winDist = Math.abs(validWin.frameWidth - capW) + Math.abs(validWin.frameHeight - capH);
    return winDist < dwmDist ? validWin : validDwm;
  }
  return base;
}

function normalizeClientCropFromVisualAttr(visualUniAttr, fallbackSize = null) {
  const invalid = {
    valid: false,
    frameWidth: 0,
    frameHeight: 0,
    clientWidth: 0,
    clientHeight: 0,
    insetLeft: 0,
    insetTop: 0,
    insetRight: 0,
    insetBottom: 0,
  };
  const attr = visualUniAttr && typeof visualUniAttr === 'object' ? visualUniAttr : null;
  const sizeObj =
    (attr && attr.size && Number(attr.size.x) > 0 && Number(attr.size.y) > 0 && attr.size) ||
    (attr &&
      attr.transform &&
      attr.transform.size &&
      Number(attr.transform.size.x) > 0 &&
      Number(attr.transform.size.y) > 0 &&
      attr.transform.size) ||
    fallbackSize;
  const frameWidth = Math.round(Number(sizeObj && sizeObj.x) || 0);
  const frameHeight = Math.round(Number(sizeObj && sizeObj.y) || 0);
  if (frameWidth <= 0 || frameHeight <= 0) return invalid;

  const prep = (attr && attr.prepareClip) || {};
  const clip = (attr && attr.transform && attr.transform.clip) || {};

  const insetLeft = Math.max(
    0,
    Math.round((Number(prep.x) || 0) * frameWidth + (Number(clip.x) || 0))
  );
  const insetTop = Math.max(
    0,
    Math.round((Number(prep.y) || 0) * frameHeight + (Number(clip.y) || 0))
  );
  const insetRight = Math.max(
    0,
    Math.round((Number(prep.z) || 0) * frameWidth + (Number(clip.z) || 0))
  );
  const insetBottom = Math.max(
    0,
    Math.round((Number(prep.w) || 0) * frameHeight + (Number(clip.w) || 0))
  );

  if (insetLeft + insetRight >= frameWidth || insetTop + insetBottom >= frameHeight) {
    return invalid;
  }

  return {
    valid: true,
    frameWidth,
    frameHeight,
    clientWidth: frameWidth - insetLeft - insetRight,
    clientHeight: frameHeight - insetTop - insetBottom,
    insetLeft,
    insetTop,
    insetRight,
    insetBottom,
  };
}

// Provenance: MediaSDK_Server.exe 1.41.2 VISUAL_CAPTURE_TYPE enum (mediasdk_proto.json)
const WINDOW_CAPTURE_TYPES = new Set([2, 3]); // CAPTURE_TYPE_WGC, CAPTURE_TYPE_BITBLT
const GAME_INJECT_CAPTURE_TYPES = new Set([4, 5]); // CAPTURE_TYPE_GAME_INJECT_TEXTURE, CAPTURE_TYPE_GAME_INJECT_MEMORY

function isValidDimensionPair(sizeObj) {
  return Boolean(
    sizeObj &&
      Number.isFinite(Number(sizeObj.x)) &&
      Number.isFinite(Number(sizeObj.y)) &&
      Number(sizeObj.x) >= 16 &&
      Number(sizeObj.y) >= 16
  );
}

function buildClientCropFrameKey(hwnd, capturedSize, windowSize) {
  const hwndStr = String(hwnd || '');
  const capW = isValidDimensionPair(capturedSize) ? Math.round(Number(capturedSize.x)) : 0;
  const capH = isValidDimensionPair(capturedSize) ? Math.round(Number(capturedSize.y)) : 0;
  const winW = isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.x)) : 0;
  const winH = isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.y)) : 0;
  return `${hwndStr}:${capW}x${capH}:${winW}x${winH}`;
}

// Resolves clean raw window client insets and source dimensions without ever feeding our own
// post-SetVisualUniAttr composed transform.clip (insets + user Fill/custom crop) back into clientCrop.
function resolveVisualClientCropState({
  backend = '',
  customUniAttrApplied = false,
  isVisualReady = false,
  visualAttr = null,
  eventReadySize = null,
  eventTransformSize = null,
  windowSize = null,
  previousClientCrop = null,
  previousFrameKey = '',
  hwnd = '',
  win32Crop = null,
  win32Queried = false,
  captureType = null,
  fallbackSourceWidth = 0,
  fallbackSourceHeight = 0,
} = {}) {
  const isClientWindowBackend = backend === 'ls_game_client_wgc' || backend === 'ls_window';
  const isGameHook = backend === 'ls_game';
  if (!isClientWindowBackend && !isGameHook) {
    return {
      clientCrop: previousClientCrop || null,
      frameKey: previousFrameKey || '',
      sourceWidth: Math.round(Number(fallbackSourceWidth) || 0),
      sourceHeight: Math.round(Number(fallbackSourceHeight) || 0),
      needsWin32Query: false,
      capturedWidth: 0,
      capturedHeight: 0,
    };
  }

  // GetVisualUniAttr and OnVisualTransformChangedEvent echo our own SetVisualUniAttr size before
  // any real frame arrives, so only trust them once the visual is actually ready.
  // Once ready, prefer the live GetVisualUniAttr / OnVisualTransformChangedEvent dimensions over
  // the initial OnVisualReadyEvent size so dynamic game/window resizes (e.g. 854x480 -> 1920x1009)
  // immediately supersede stale startup dimensions.
  const realCapturedSize =
    (isVisualReady && visualAttr && isValidDimensionPair(visualAttr.size) && visualAttr.size) ||
    (isVisualReady && isValidDimensionPair(eventTransformSize) && eventTransformSize) ||
    (isValidDimensionPair(eventReadySize) && eventReadySize) ||
    null;

  const capW = realCapturedSize ? Math.round(Number(realCapturedSize.x)) : 0;
  const capH = realCapturedSize ? Math.round(Number(realCapturedSize.y)) : 0;
  const frameKey = buildClientCropFrameKey(hwnd, realCapturedSize, windowSize);
  const validPrevCrop = previousClientCrop && previousClientCrop.valid ? previousClientCrop : null;
  const validWin32Crop = win32Crop && win32Crop.valid ? win32Crop : null;

  // Once SetVisualUniAttr has been applied, visualAttr.transform.clip holds OUR composed clip
  // (window insets + user Fill/custom crop) and must never be re-parsed as raw window insets.
  let attrCrop = null;
  let attrHasInsets = false;
  if (!customUniAttrApplied) {
    const fallbackSize = realCapturedSize || windowSize || null;
    const parsed = normalizeClientCropFromVisualAttr(visualAttr, fallbackSize);
    if (parsed.valid) {
      attrCrop = parsed;
      attrHasInsets =
        parsed.insetLeft > 0 ||
        parsed.insetTop > 0 ||
        parsed.insetRight > 0 ||
        parsed.insetBottom > 0;
    }
  }

  const capTypeNum =
    captureType === null || captureType === undefined ? null : Number(captureType);
  const gameHookFellBackToWindow = isGameHook && WINDOW_CAPTURE_TYPES.has(capTypeNum);
  const gameHookConfirmedInject = isGameHook && GAME_INJECT_CAPTURE_TYPES.has(capTypeNum);

  if (isClientWindowBackend || gameHookFellBackToWindow) {
    let chosenCrop = null;
    // The WGC wrapper may report title-bar insets even for a client-only
    // texture (scrcpy/D3D11). Verify the first frame against Win32 before
    // caching those insets. Keep the SDK clip if the query is unavailable.
    if (attrHasInsets && backend !== 'ls_game_client_wgc') {
      chosenCrop = attrCrop;
    } else if (validWin32Crop) {
      chosenCrop = validWin32Crop;
    } else if (validPrevCrop && previousFrameKey && previousFrameKey === frameKey) {
      chosenCrop = validPrevCrop;
    } else if (hwnd && !win32Queried) {
      return {
        clientCrop: validPrevCrop,
        frameKey,
        sourceWidth: validPrevCrop
          ? validPrevCrop.clientWidth
          : Math.round(Number(fallbackSourceWidth) || 0),
        sourceHeight: validPrevCrop
          ? validPrevCrop.clientHeight
          : Math.round(Number(fallbackSourceHeight) || 0),
        needsWin32Query: true,
        capturedWidth: capW,
        capturedHeight: capH,
      };
    } else if (attrHasInsets) {
      chosenCrop = attrCrop;
    } else if (validPrevCrop) {
      chosenCrop = validPrevCrop;
    } else if (!customUniAttrApplied && attrCrop) {
      chosenCrop = attrCrop;
    }

    if (chosenCrop && chosenCrop.valid) {
      return {
        clientCrop: chosenCrop,
        frameKey,
        sourceWidth: chosenCrop.clientWidth,
        sourceHeight: chosenCrop.clientHeight,
        needsWin32Query: false,
        capturedWidth: capW,
        capturedHeight: capH,
      };
    }

    const fallbackW =
      capW ||
      (isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.x)) : 0) ||
      Math.round(Number(fallbackSourceWidth) || 0);
    const fallbackH =
      capH ||
      (isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.y)) : 0) ||
      Math.round(Number(fallbackSourceHeight) || 0);
    return {
      clientCrop: null,
      frameKey,
      sourceWidth: fallbackW,
      sourceHeight: fallbackH,
      needsWin32Query: false,
      capturedWidth: capW,
      capturedHeight: capH,
    };
  }

  // ls_game hook path
  if (!customUniAttrApplied && attrHasInsets && !gameHookConfirmedInject) {
    return {
      clientCrop: attrCrop,
      frameKey,
      sourceWidth: attrCrop.clientWidth,
      sourceHeight: attrCrop.clientHeight,
      needsWin32Query: false,
      capturedWidth: capW,
      capturedHeight: capH,
    };
  }

  if (validPrevCrop && !gameHookConfirmedInject) {
    if (previousFrameKey && previousFrameKey === frameKey) {
      return {
        clientCrop: validPrevCrop,
        frameKey,
        sourceWidth: validPrevCrop.clientWidth,
        sourceHeight: validPrevCrop.clientHeight,
        needsWin32Query: false,
        capturedWidth: capW,
        capturedHeight: capH,
      };
    }
    if (validWin32Crop) {
      return {
        clientCrop: validWin32Crop,
        frameKey,
        sourceWidth: validWin32Crop.clientWidth,
        sourceHeight: validWin32Crop.clientHeight,
        needsWin32Query: false,
        capturedWidth: capW,
        capturedHeight: capH,
      };
    }
    if (hwnd && !win32Queried) {
      return {
        clientCrop: validPrevCrop,
        frameKey,
        sourceWidth: validPrevCrop.clientWidth,
        sourceHeight: validPrevCrop.clientHeight,
        needsWin32Query: true,
        capturedWidth: capW,
        capturedHeight: capH,
      };
    }
    return {
      clientCrop: validPrevCrop,
      frameKey,
      sourceWidth: validPrevCrop.clientWidth,
      sourceHeight: validPrevCrop.clientHeight,
      needsWin32Query: false,
      capturedWidth: capW,
      capturedHeight: capH,
    };
  }

  // Hooked swapchain backbuffer is already client-area only (never treat our Fill/user crop as insets)
  const hookW =
    capW ||
    (isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.x)) : 0) ||
    Math.round(Number(fallbackSourceWidth) || 0);
  const hookH =
    capH ||
    (isValidDimensionPair(windowSize) ? Math.round(Number(windowSize.y)) : 0) ||
    Math.round(Number(fallbackSourceHeight) || 0);
  return {
    clientCrop: null,
    frameKey,
    sourceWidth: hookW,
    sourceHeight: hookH,
    needsWin32Query: false,
    capturedWidth: capW,
    capturedHeight: capH,
  };
}

function isScrcpyVideo(exe, cls) {
  return (exe === 'scrcpy.exe' || exe === 'scrcpy') && (!cls || /^SDL/i.test(cls));
}

// Provenance: MediaSDK_Server.exe 1.41.2 SourceMgr::CreateGameSource (forbidGameInject=true) +
// SourceMgr::ApplyGameWindowClientClip. Passing forbidGameInject=true creates a WGC window source
// (implVersion=2) wrapped as a game source so MediaSDK_Server natively clips window borders/titlebar.
function buildClientAreaWindowCreateParams(rawWindowParam, options = {}) {
  const sanitized = sanitizeWindowParam(rawWindowParam);
  // Older profiles can request BitBlt, which cannot read an SDL swap chain.
  const forceWinrt = options.forceWinrt !== false ||
    isScrcpyVideo(normalizeExeBasename(sanitized.executeName), sanitized.className);
  sanitized.showCursor = options.showCursor !== false;
  sanitized.compatiable = !forceWinrt;
  const fps = Math.max(1, Number(options.fps) || 60);

  return {
    forceWinrt,
    windowParam: sanitized,
    gameClientWindowParam: {
      gameParam: sanitized,
      limitFps: fps,
      implVersion: 2,
      enableCpu: false,
      enableLimit: true,
      errorReportTime: 5,
      forbidGameInject: true,
    },
    windowFallbackParam: {
      windowParam: sanitized,
      forceWinrt,
      implVersion: forceWinrt ? 2 : 1,
    },
  };
}

function resolveMonitorParamForLayer(payload, monitors) {
  const did = String(payload?.did || '').trim().toLowerCase();
  const selected = did
    ? monitors.find(m => String(m?.did || '').trim().toLowerCase() === did)
    : monitors.find(m => m && payload?.index != null && Number(m.index) === Number(payload.index));
  if (!selected) throw new Error('Selected display unavailable. Refresh devices and select the display again.');
  return selected;
}

function resolveLayerWithLiveSourceSize(layer, entry = null) {
  const safeLayer = layer && typeof layer === 'object' ? { ...layer } : {};
  if (!entry || typeof entry !== 'object') {
    return safeLayer;
  }
  const backend = String(entry.backend || '');
  // Display-scaled native Browser Sources deliver a smaller SharedMemory texture while keeping
  // logical sourceWidth/sourceHeight intact for the editor UI; map the capture texture to layer.width/height.
  // The compatibility path delivers a bw x bh PNG as ls_image, so key on the
  // browser kind plus a recorded capture size, not only on ls_browser.
  if (
    String(entry.kind || '').toLowerCase() === 'browser' &&
    (backend === 'ls_browser' || backend === 'ls_image')
  ) {
    const capW = Number(entry.captureWidth) || 0;
    const capH = Number(entry.captureHeight) || 0;
    if (Number.isFinite(capW) && capW >= 16 && Number.isFinite(capH) && capH >= 16) {
      // Crop edges are authored in logical source pixels. Convert them into
      // capture-texture pixels so size/scale/clip all describe the real
      // texture; otherwise a cropped (e.g. auto-fit) overlay keeps a logical
      // size denominator and its content spills past the layer box.
      const logicalW = Number(safeLayer.sourceWidth) > 0 ? Number(safeLayer.sourceWidth) : capW;
      const logicalH =
        Number(safeLayer.sourceHeight) > 0 ? Number(safeLayer.sourceHeight) : capH;
      const ratioX = capW / logicalW;
      const ratioY = capH / logicalH;
      safeLayer.cropLeft = Math.max(0, Number(safeLayer.cropLeft) || 0) * ratioX;
      safeLayer.cropRight = Math.max(0, Number(safeLayer.cropRight) || 0) * ratioX;
      safeLayer.cropTop = Math.max(0, Number(safeLayer.cropTop) || 0) * ratioY;
      safeLayer.cropBottom = Math.max(0, Number(safeLayer.cropBottom) || 0) * ratioY;
      safeLayer.sourceWidth = capW;
      safeLayer.sourceHeight = capH;
    }
    return safeLayer;
  }
  const isLiveCaptureBackend =
    backend === 'ls_game' ||
    backend === 'ls_game_client_wgc' ||
    backend === 'ls_window' ||
    backend === 'ls_monitor' ||
    backend === 'ls_bytelink' ||
    backend === 'ls_fav' ||
    backend === 'ls_camera' ||
    // Achromatic color-key media/image layers render in a Chromium
    // window sized to the (possibly clamped) capture texture, not the
    // authored source size; describe the real texture like ls_fav.
    Boolean(entry.colorKey) ||
    String(entry.kind || '').toLowerCase() === 'camera';
  if (!isLiveCaptureBackend) {
    return safeLayer;
  }
  const liveW = Number(entry.sourceWidth) || 0;
  const liveH = Number(entry.sourceHeight) || 0;
  if (Number.isFinite(liveW) && liveW >= 16 && Number.isFinite(liveH) && liveH >= 16) {
    // New media layers initially have a canvas-sized box and no file metadata.
    // Mirror the editor's first fit, without changing a user's PiP, crop or lock.
    if (backend === 'ls_fav' && !safeLayer.locked && !safeLayer.ratioLocked &&
        (liveW !== safeLayer.sourceWidth || liveH !== safeLayer.sourceHeight) &&
        !safeLayer.x && !safeLayer.y && !safeLayer.cropLeft && !safeLayer.cropTop &&
        !safeLayer.cropRight && !safeLayer.cropBottom &&
        safeLayer.width === safeLayer.sourceWidth && safeLayer.height === safeLayer.sourceHeight) {
      const scale = Math.min(safeLayer.width / liveW, safeLayer.height / liveH);
      safeLayer.x = (safeLayer.width - liveW * scale) / 2;
      safeLayer.y = (safeLayer.height - liveH * scale) / 2;
      safeLayer.width = liveW * scale;
      safeLayer.height = liveH * scale;
    }
    // Crops are authored by the editor in profile source units, as
    // fractions of that size (the local preview composer maps them the
    // same way: compute_cropped_source_rect scales crop by
    // buffer/profile-source). When the live texture differs — display
    // DPI scaling (logical 1536x864 profile vs physical 1920x1080
    // texture), a window/game resized after the profile was saved, or
    // a profile size that still includes the window frame while the
    // live size is client-only — overwriting sourceWidth/Height
    // without rescaling the crop makes the crop window the wrong size
    // and off-center (measured for zoom: 2x became 1.67x-4x, cursor up
    // to ~400 canvas px off the box center), even though it stayed
    // inside the box. Rescale every live-capture crop by the same
    // ratio, like the browser path above, so the MediaSDK canvas and
    // the local preview show the identical crop window.
    {

      const authoredW = Number(safeLayer.sourceWidth) || 0;
      const authoredH = Number(safeLayer.sourceHeight) || 0;
      if (authoredW >= 16 && authoredH >= 16 &&
          (Math.abs(authoredW - liveW) >= 1 || Math.abs(authoredH - liveH) >= 1)) {
        const ratioX = liveW / authoredW;
        const ratioY = liveH / authoredH;
        safeLayer.cropLeft = Math.max(0, Number(safeLayer.cropLeft) || 0) * ratioX;
        safeLayer.cropRight = Math.max(0, Number(safeLayer.cropRight) || 0) * ratioX;
        safeLayer.cropTop = Math.max(0, Number(safeLayer.cropTop) || 0) * ratioY;
        safeLayer.cropBottom = Math.max(0, Number(safeLayer.cropBottom) || 0) * ratioY;
      }
    }
    safeLayer.sourceWidth = liveW;
    safeLayer.sourceHeight = liveH;
  }
  return safeLayer;
}

function shouldResyncDynamicVisual({
  liveWidth = 0,
  liveHeight = 0,
  appliedRawWidth = 0,
  appliedRawHeight = 0,
  captureType = null,
  appliedCaptureType = null,
} = {}) {
  const capChanged =
    captureType !== null &&
    captureType !== undefined &&
    Number.isFinite(Number(captureType)) &&
    (appliedCaptureType === null ||
      appliedCaptureType === undefined ||
      Number(captureType) !== Number(appliedCaptureType));
  if (capChanged) {
    return true;
  }
  const lw = Number(liveWidth) || 0;
  const lh = Number(liveHeight) || 0;
  if (!Number.isFinite(lw) || !Number.isFinite(lh) || lw < 16 || lh < 16) {
    return false;
  }
  const aw = Number(appliedRawWidth) || 0;
  const ah = Number(appliedRawHeight) || 0;
  if (!Number.isFinite(aw) || !Number.isFinite(ah) || aw < 16 || ah < 16) {
    return true;
  }
  return Math.abs(lw - aw) >= 2 || Math.abs(lh - ah) >= 2;
}

function composeLayerTransformWithClientCrop(
  layer,
  canvasW,
  canvasH,
  fps,
  visualType,
  clientCrop = null
) {
  const safeLayer = layer && typeof layer === 'object' ? layer : {};
  const hasClientCrop = Boolean(
    clientCrop &&
      clientCrop.valid &&
      Number(clientCrop.frameWidth) > 0 &&
      Number(clientCrop.frameHeight) > 0 &&
      Number(clientCrop.clientWidth) > 0 &&
      Number(clientCrop.clientHeight) > 0
  );

  const rawW = hasClientCrop
    ? Number(clientCrop.frameWidth)
    : Math.max(1, Number(safeLayer.sourceWidth) || canvasW);
  const rawH = hasClientCrop
    ? Number(clientCrop.frameHeight)
    : Math.max(1, Number(safeLayer.sourceHeight) || canvasH);

  const insetL = hasClientCrop ? Math.max(0, Number(clientCrop.insetLeft) || 0) : 0;
  const insetT = hasClientCrop ? Math.max(0, Number(clientCrop.insetTop) || 0) : 0;
  const insetR = hasClientCrop ? Math.max(0, Number(clientCrop.insetRight) || 0) : 0;
  const insetB = hasClientCrop ? Math.max(0, Number(clientCrop.insetBottom) || 0) : 0;

  const clientW = Math.max(1, rawW - insetL - insetR);
  const clientH = Math.max(1, rawH - insetT - insetB);

  const userCropL = Math.max(0, Number(safeLayer.cropLeft) || 0);
  const userCropT = Math.max(0, Number(safeLayer.cropTop) || 0);
  const userCropR = Math.max(0, Number(safeLayer.cropRight) || 0);
  const userCropB = Math.max(0, Number(safeLayer.cropBottom) || 0);

  const maxUserH = Math.max(0, clientW - 1);
  const maxUserV = Math.max(0, clientH - 1);
  const clampedL = Math.min(userCropL, maxUserH);
  const clampedR = Math.min(userCropR, Math.max(0, maxUserH - clampedL));
  const clampedT = Math.min(userCropT, maxUserV);
  const clampedB = Math.min(userCropB, Math.max(0, maxUserV - clampedT));

  let totalClipL = insetL + clampedL;
  let totalClipT = insetT + clampedT;
  let totalClipR = insetR + clampedR;
  let totalClipB = insetB + clampedB;

  const clippedW = Math.max(1, rawW - totalClipL - totalClipR);
  const clippedH = Math.max(1, rawH - totalClipT - totalClipB);

  // The painted rect must fill the resize box exactly, even when the
  // box is narrower than 4px: a 4px floor would paint outside the
  // resize line.
  const rawDispW = Number(safeLayer.width);
  const rawDispH = Number(safeLayer.height);
  const dispW = Number.isFinite(rawDispW) && rawDispW > 0 ? rawDispW : canvasW;
  const dispH = Number.isFinite(rawDispH) && rawDispH > 0 ? rawDispH : canvasH;
  const scaleX = dispW / clippedW;
  const scaleY = dispH / clippedH;
  const x = Number.isFinite(Number(safeLayer.x)) ? Number(safeLayer.x) : 0;
  const y = Number.isFinite(Number(safeLayer.y)) ? Number(safeLayer.y) : 0;

  // Parent Group/NestedScene clip (canvas rect [left, top, right,
  // bottom], set by the editor's flatten_scene_layers): the local
  // preview already intersects painting with it, but the live canvas
  // never received it, so a child overhanging its parent spilled past
  // the parent's resize line on air. Convert the canvas-space cuts
  // into source-space clip (mirrored axes cut the opposite source
  // edge) and move the painted origin to the intersection corner;
  // scale is unchanged, so content does not stretch, it is cut.
  let paintX = x;
  let paintY = y;
  let parentClippedAway = false;
  const parentClip = Array.isArray(safeLayer.parentClip) ? safeLayer.parentClip : null;
  if (parentClip && parentClip.length === 4 && parentClip.every((v) => Number.isFinite(Number(v)))) {
    const cutL = Math.max(0, Number(parentClip[0]) - x);
    const cutT = Math.max(0, Number(parentClip[1]) - y);
    const cutR = Math.max(0, x + dispW - Number(parentClip[2]));
    const cutB = Math.max(0, y + dispH - Number(parentClip[3]));
    if (cutL + cutR >= dispW || cutT + cutB >= dispH) {
      parentClippedAway = true;
    } else if (cutL > 0 || cutT > 0 || cutR > 0 || cutB > 0) {
      const srcCutL = cutL / scaleX;
      const srcCutR = cutR / scaleX;
      const srcCutT = cutT / scaleY;
      const srcCutB = cutB / scaleY;
      if (safeLayer.flipH) {
        totalClipL += srcCutR;
        totalClipR += srcCutL;
      } else {
        totalClipL += srcCutL;
        totalClipR += srcCutR;
      }
      if (safeLayer.flipV) {
        totalClipT += srcCutB;
        totalClipB += srcCutT;
      } else {
        totalClipT += srcCutT;
        totalClipB += srcCutB;
      }
      paintX = x + cutL;
      paintY = y + cutT;
    }
  }

  // MediaSDK pre-crops the texture by the clip and RE-ORIGINS it: the
  // cropped window's top-left becomes the texture origin, and the SDK
  // paints a rect of (clipped size * scale) whose top-left is exactly
  // `translate`. Proven twice on installed builds: run #12 zoom-follow
  // (prepareClip) and run #17 ordinary Window Capture (transform.clip)
  // both painted the box-sized cropped rect shifted up/left by
  // totalClip * scale when translate was shifted back by that amount —
  // content spilling out of the left resize line with an empty black
  // strip inside the right of the box, and Alt+drag crop changes
  // appearing to do nothing because the whole rect sat offset from the
  // box. So translate is the painted box origin itself for EVERY
  // layer; subtracting the clip double-counts it.
  //
  // Zoom-follow layers additionally express the crop as prepareClip
  // (the normalized crop MediaSDK itself applies for window client
  // insets, ApplyGameWindowClientClip) and zero transform.clip, which
  // is the combination proven to track the cursor inside the box.
  // Ordinary layers keep transform.clip, which the run #17 screenshot
  // proves does crop the texture to the box size.
  const zoomFollow = safeLayer.zoomFollow === true;
  const prepareClip = zoomFollow
    ? {
        x: totalClipL / rawW,
        y: totalClipT / rawH,
        z: totalClipR / rawW,
        w: totalClipB / rawH,
      }
    : { x: 0, y: 0, z: 0, w: 0 };
  const transformClip = zoomFollow
    ? { x: 0, y: 0, z: 0, w: 0 }
    : { x: totalClipL, y: totalClipT, z: totalClipR, w: totalClipB };

  return {
    type: Number(visualType) || 3,
    layout: 0, // LAYOUT_NONE
    canvasSize: { x: canvasW, y: canvasH },
    size: { x: rawW, y: rawH },
    // Explicitly set proto3_optional prepareClip (zero for ordinary layers,
    // the normalized crop for zoom-follow layers) because totalClip already
    // incorporates any MediaSDK ApplyGameWindowClientClip insets; omitting
    // prepareClip leaves MediaSDK's own normalized top clip active and
    // double-crops the top edge of Game/Window captures.
    prepareClip,
    fps,
    visible: safeLayer.visible !== false && !parentClippedAway,
    locked: Boolean(safeLayer.locked),
    unlimitedMove: true,
    transform: {
      size: { x: rawW, y: rawH },
      scale: { x: scaleX, y: scaleY },
      translate: { x: paintX, y: paintY },
      clip: transformClip,
      flipH: Boolean(safeLayer.flipH),
      flipV: Boolean(safeLayer.flipV),
      angle: Number(safeLayer.angle) || 0,
    },
  };
}

function windowPid(w) {
  return parsePositivePid(w.pid) || parsePositivePid(w.processId);
}

function windowExe(w) {
  return String(w.executeName || w.exeName || w.exePath || w.exe || '').trim().replace(/^"|"$/g, '');
}

function windowTitle(w) {
  return String(w.titleName || w.windowTitle || w.title || '');
}

function sanitizeWindowParam(rawParam) {
  const src = rawParam && typeof rawParam === 'object' ? rawParam : {};
  const hwndStr = normalizeHwndKey(src.hwnd);
  const pid = windowPid(src);
  const out = {
    hwnd: hwndStr ? hwndStr : 0,
    pid: pid ? String(pid) : 0,
    className: String(src.className || ''),
    executeName: windowExe(src),
    titleName: windowTitle(src),
    iconBase64: '',
    windowSize: {
      x: Math.max(0, Number(src.windowSize && src.windowSize.x) || 0),
      y: Math.max(0, Number(src.windowSize && src.windowSize.y) || 0),
    },
  };
  if (typeof src.compatiable === 'boolean') out.compatiable = src.compatiable;
  if (typeof src.showCursor === 'boolean') out.showCursor = src.showCursor;
  if (typeof src.minimized === 'boolean') out.minimized = src.minimized;
  return out;
}

// Compare the picker label and the raw Win32 caption without rewriting the live SDK payload.
function windowTitleKey(title) {
  return title.trim().toLowerCase().replace(/^\[[^\]]+\.exe\]\s*:?\s*/, '')
    .replace(/^\(\d+\)\s+/, '').replace(/\s+/g, ' ');
}

function gameExeKey(exe) {
  // Unreal's packaged process and the short SDK/OBS name can differ by this suffix.
  return exe.replace(/\.exe$/, '').replace(/-win(?:32|64)-shipping$/, '');
}

const JAVA_EXE = /^javaw?(?:\.exe)?$/;
const MINECRAFT_TITLE = /^minecraft\b(?!\s+(?:launcher|server)\b)/;
const JAVA_GAME_CLASS = /^(?:glfw\d+|sdl_app|lwjgl)$/;
const UWP_CLASS = /^(?:applicationframewindow|windows\.ui\.core\.corewindow)$/;
const AUXILIARY_TITLE = /\b(?:launcher|crash reporter)\b/;

function resolveLiveWindowParam(savedPayload, enumeratedWindows) {
  const base = sanitizeWindowParam(savedPayload);
  const savedHwnd = normalizeHwndKey(base.hwnd);
  const savedPid = Number(base.pid);
  const savedExe = normalizeExeBasename(base.executeName);
  const savedKey = gameExeKey(savedExe);
  const savedTitle = windowTitleKey(base.titleName);
  const savedClass = base.className.trim().toLowerCase();
  const savedJava = JAVA_EXE.test(savedExe);
  const mirror = isScrcpyVideo(savedExe, savedClass);
  const minecraft = MINECRAFT_TITLE.test(savedTitle) &&
    (savedJava || (!savedExe && JAVA_GAME_CLASS.test(savedClass)));
  let winner = null;
  let best = 0;
  let ambiguous = false;
  for (const w of enumeratedWindows || []) {
    const hwnd = normalizeHwndKey(w?.hwnd);
    if (!hwnd) continue; // own studio window is a valid capture target
    const pid = windowPid(w);
    const exe = normalizeExeBasename(windowExe(w));
    const title = windowTitleKey(windowTitle(w));
    const cls = String(w.className || '').trim().toLowerCase();
    const sameClass = savedClass && savedClass === cls;
    const sameTitle = savedTitle && savedTitle === title;
    const samePid = savedPid && savedPid === pid;
    const exact = hwnd === savedHwnd && (!savedPid || samePid);
    const sameOwner = exact && samePid;
    const uwp = UWP_CLASS.test(savedClass) && UWP_CLASS.test(cls);

    if (savedTitle && title && AUXILIARY_TITLE.test(savedTitle) !== AUXILIARY_TITLE.test(title)) continue;
    if (mirror) {
      // scrcpy has a separate process per device. Never follow the executable
      // alone to a different phone or a console with a matching caption.
      if (!isScrcpyVideo(exe, cls) || !(sameOwner || sameTitle)) continue;
    } else if (minecraft) {
      // A JVM alone is not identity. Without process metadata, require both
      // Minecraft captions and game window classes, including SDL -> GLFW changes.
      if (exe && !JAVA_EXE.test(exe)) continue;
      if (!(sameOwner && sameClass)) {
        if (!MINECRAFT_TITLE.test(title)) continue;
        if ((!savedExe || !exe) && !(JAVA_GAME_CLASS.test(savedClass) && JAVA_GAME_CLASS.test(cls))) continue;
      }
    } else if (!savedExe || !exe) {
      if (!sameOwner && !(sameTitle && (sameClass || uwp))) continue;
    } else if (savedJava || JAVA_EXE.test(exe)) {
      if (!savedJava || !JAVA_EXE.test(exe) || !(sameTitle || sameOwner)) continue;
    } else if (savedExe === 'applicationframehost.exe' || exe === 'applicationframehost.exe') {
      // The SDK can name the UWP app where Win32 names its shared frame host.
      if (savedExe !== exe && !uwp) continue;
      if (!sameTitle && !(sameOwner && savedExe === exe)) continue;
    } else if (savedExe !== exe) {
      if (!savedKey || savedKey !== gameExeKey(exe) || !(sameTitle || sameClass || sameOwner)) continue;
    } else if (DESKTOP_WGC_EXE_SET.has(exe) && !sameOwner && !sameTitle) {
      // A different document or application can use the same browser/desktop host.
      continue;
    }

    // A recycled handle with a different owner gives no preference. Among
    // reopened instances, prefer the saved caption and class over a recycled PID.
    const score = (sameOwner ? 32 : 0) + (sameTitle ? 16 : 0) + (sameClass ? 8 : 0) +
      (samePid ? 4 : 0) + (exact ? 2 : 0) + 1;
    if (score > best) {
      winner = w;
      best = score;
      ambiguous = false;
    } else if (score === best) {
      if (normalizeHwndKey(winner.hwnd) !== hwnd) ambiguous = true;
      else if (!windowPid(winner) && pid) winner = w;
    }
  }
  if (!winner || ambiguous) return { windowParam: base, matchedLive: false, reResolved: false };

  // Resolve aliases on the live row itself. Spreading the saved payload first
  // lets a stale pid/executeName/titleName hide processId/exeName/windowTitle.
  const resolved = sanitizeWindowParam(winner);
  if (base.showCursor !== undefined) resolved.showCursor = base.showCursor;
  if (base.compatiable !== undefined) resolved.compatiable = base.compatiable;
  return {
    windowParam: resolved,
    matchedLive: true,
    reResolved: resolved.hwnd !== savedHwnd || Boolean(savedPid && resolved.pid && Number(resolved.pid) !== savedPid),
  };
}

function analyzeBitmapPixels(bgraBuffer, width, height) {
  const w = Math.floor(Number(width) || 0);
  const h = Math.floor(Number(height) || 0);
  const totalPixels = w * h;
  if (
    w <= 0 ||
    h <= 0 ||
    !bgraBuffer ||
    !(Buffer.isBuffer(bgraBuffer) || bgraBuffer instanceof Uint8Array) ||
    bgraBuffer.length < totalPixels * 4
  ) {
    return {
      ok: false,
      width: Math.max(0, w),
      height: Math.max(0, h),
      nonBlackRatio: 0,
      meanLuma: 0,
    };
  }

  let nonBlackCount = 0;
  let lumaSum = 0;
  const byteLen = totalPixels * 4;

  for (let i = 0; i < byteLen; i += 4) {
    const b = bgraBuffer[i];
    const g = bgraBuffer[i + 1];
    const r = bgraBuffer[i + 2];
    const a = bgraBuffer[i + 3];
    if (a === 0) continue;

    const alphaScale = a === 255 ? 1 : a / 255;
    const luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) * alphaScale;
    lumaSum += luma;
    if (luma > 6.0 || r > 12 || g > 12 || b > 12) {
      nonBlackCount += 1;
    }
  }

  const nonBlackRatio = Number((nonBlackCount / totalPixels).toFixed(6));
  const meanLuma = Number((lumaSum / totalPixels).toFixed(3));
  const ok = Boolean(w >= 640 && nonBlackRatio > 0.05 && meanLuma > 3.0);

  return {
    ok,
    width: w,
    height: h,
    nonBlackRatio,
    meanLuma,
  };
}

// Verified against TikTok LIVE Studio 1.41.2 (mediasdk_proto.json & 31530.7cbf40ea.js module 872069)
const VISUAL_FILTER_TYPE = Object.freeze({
  VISUAL_FILTER_NONE: 0,
  VISUAL_FILTER_CORNER: 1,
  VISUAL_FILTER_EDGE: 2,
  VISUAL_FILTER_OVERLAY: 3,
  VISUAL_FILTER_COLOR_ADJUST: 4,
  VISUAL_FILTER_CHROMA_KEY: 5,
  VISUAL_FILTER_HINT: 6,
  VISUAL_FILTER_COLOR_LUT: 7,
  VISUAL_FILTER_SHARPNESS: 8,
  VISUAL_FILTER_SCALE: 9,
  VISUAL_FILTER_SHAPE: 10,
  VISUAL_FILTER_SOURCE_SHAPE: 11,
});

// ---- Achromatic (black/white/gray) color key -------------------------------
// The MediaSDK chroma filter keys in chroma space, where black, white and
// every gray share chroma (0,0): a black key leaves the background up or
// erases gray/white subject parts, a white key does the mirror damage.
// Achromatic keys therefore never go to MediaSDK. Sources the bridge can
// render itself (media file, image, camera, browser paint path) are keyed
// by full RGB distance in a Chromium WebGL page / bitmap pass instead,
// with the exact formula the local preview uses
// (crates win_preview/composer.rs apply_chroma_key): distance is the
// normalized RGB distance scaled by 1.4, Similarity is the hard-key
// radius, Smoothness the soft-edge width, both in slider units / 100.
// Native capture textures (window/game/monitor/mobile cast) expose no
// pixels to the bridge, so they cannot be RGB-keyed here; their
// achromatic filter is dropped (background stays, subject intact)
// rather than sent to the chroma filter that would eat gray subject
// parts. Saturated keys (green/blue/magenta screens) keep the MediaSDK
// chroma filter unchanged.
const COLOR_KEY_ACHROMATIC_MAX_SPREAD = 24;

function colorKeyRgbFromSpec(spec) {
  if (!spec || typeof spec !== 'object') return null;
  const raw = Array.isArray(spec.keyColorRgb) ? spec.keyColorRgb : null;
  if (raw && raw.length >= 3) {
    return [0, 1, 2].map((i) =>
      Math.max(0, Math.min(255, Math.round(Number(raw[i]) || 0)))
    );
  }
  if (spec.color !== undefined && spec.color !== null) {
    const rgb = Math.round(clampFinite(spec.color, 0, 0xffffff, 0x00ff00));
    return [(rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff];
  }
  return null;
}

function isAchromaticRgb(rgb) {
  if (!Array.isArray(rgb) || rgb.length < 3) return false;
  return Math.max(rgb[0], rgb[1], rgb[2]) - Math.min(rgb[0], rgb[1], rgb[2]) <=
    COLOR_KEY_ACHROMATIC_MAX_SPREAD;
}

// Normalized color-key spec for one chroma_key filter spec, or null when
// the filter is not an enabled achromatic key. The Rust side flags these
// with colorKey:true + keyColorRgb; the achromatic check is repeated
// here (and derived from `color` when the flag is absent) so preview
// and live output can never disagree about which path a key takes.
function normalizeColorKeySpec(spec) {
  if (!spec || typeof spec !== 'object') return null;
  if (String(spec.kind || '').trim().toLowerCase() !== 'chroma_key') return null;
  if (spec.enabled === false) return null;
  const keyColorRgb = colorKeyRgbFromSpec(spec);
  if (!keyColorRgb || !isAchromaticRgb(keyColorRgb)) return null;
  return {
    keyColorRgb,
    similarity: clampFinite(spec.similarity, 0, 100, 14),
    smoothness: clampFinite(spec.smoothness, 0, 100, 5),
    spill: clampFinite(spec.spill, 0, 100, 10),
    opacity: clampFinite(spec.opacity, 0, 100, 100),
    contrast: clampFinite(spec.contrast, -100, 100, 0),
    brightness: clampFinite(spec.brightness, -100, 100, 0),
    gamma: clampFinite(spec.gamma, -100, 100, 0),
    opaqueSource: spec.opaqueSource === true,
  };
}

// Any-color chroma spec (green/blue/magenta/white/gray/...): native
// capture (window/game/monitor) is keyed by RGB distance in Chromium,
// because MediaSDK chroma on those textures left the background up.
function normalizeChromaKeySpec(spec) {
  if (!spec || typeof spec !== 'object') return null;
  if (String(spec.kind || '').trim().toLowerCase() !== 'chroma_key') return null;
  if (spec.enabled === false) return null;
  const keyColorRgb = colorKeyRgbFromSpec(spec);
  if (!keyColorRgb) return null;
  return { keyColorRgb,
    similarity: clampFinite(spec.similarity, 0, 100, 14),
    smoothness: clampFinite(spec.smoothness, 0, 100, 5),
    spill: clampFinite(spec.spill, 0, 100, 10),
    opacity: clampFinite(spec.opacity, 0, 100, 100),
    contrast: clampFinite(spec.contrast, -100, 100, 0),
    brightness: clampFinite(spec.brightness, -100, 100, 0),
    gamma: clampFinite(spec.gamma, -100, 100, 0),
    opaqueSource: spec.opaqueSource === true };
}
function layerChromaKeySpec(layer) {
  const filters = Array.isArray(layer?.filters) ? layer.filters : [];
  for (const f of filters) { const s = normalizeChromaKeySpec(f); if (s) return s; }
  return null;
}
// Connected-background mask for ANY key color (black/white/green/blue/...):
// flood-fill from the frame border through pixels close to the key color,
// so only background connected to the edge is removed and same-colored
// subject interior (black hair, green shirt) survives. Self-contained: its
// source is injected into the keying page, and unit tests call it directly.
// Guard: a mask covering almost the whole frame means the flood leaked
// (or the readback frame was all key-colored, e.g. desktop-capture alpha
// premultiplied the RGB to black) — usable=false then, and the page falls
// back to per-pixel RGB-distance keying instead of blanking the subject.
// A mask covering almost nothing is likewise not usable: global distance
// keying handles disconnected background pockets better.
function computeConnectedKeyMask(data, width, height, spec) {
  const mw = Math.floor(Number(width) || 0);
  const mh = Math.floor(Number(height) || 0);
  const rgb = spec && Array.isArray(spec.keyColorRgb) ? spec.keyColorRgb : null;
  if (!data || mw < 2 || mh < 2 || !rgb || data.length < mw * mh * 4) {
    return { mask: null, coverage: 0, usable: false, reason: 'invalid' };
  }
  let alphaZero = 0;
  for (let i = 3; i < mw * mh * 4; i += 4) if (data[i] < 16) alphaZero += 1;
  if (alphaZero > mw * mh * 0.5) {
    // Readback lost its RGB to alpha premultiplication (capture frames
    // can carry alpha 0): every pixel reads key-black, flood would eat
    // the whole frame. Refuse the mask; distance keying on the GPU
    // texture (unpremultiplied) still sees the real subject.
    return { mask: null, coverage: 0, usable: false, reason: 'alpha' };
  }
  const sim = (Number(spec.similarity) || 0) * 0.01;
  const smooth = (Number(spec.smoothness) || 0) * 0.01;
  const thr = ((sim + smooth * 0.5) / 1.4) * 255;
  const thr2 = thr * thr;
  const isKey = (i) => {
    const dr = data[i] - rgb[0], dg = data[i + 1] - rgb[1], db = data[i + 2] - rgb[2];
    return dr * dr + dg * dg + db * db <= thr2;
  };
  const mask = new Uint8Array(mw * mh);
  const queue = new Int32Array(mw * mh);
  let qh = 0, qt = 0;
  const seed = (x, y) => {
    const idx = y * mw + x;
    if (!mask[idx] && isKey(idx * 4)) { mask[idx] = 1; queue[qt++] = idx; }
  };
  for (let x = 0; x < mw; x++) { seed(x, 0); seed(x, mh - 1); }
  for (let y = 0; y < mh; y++) { seed(0, y); seed(mw - 1, y); }
  while (qh < qt) {
    const idx = queue[qh++]; const x = idx % mw, y = (idx / mw) | 0;
    if (x > 0) seed(x - 1, y); if (x < mw - 1) seed(x + 1, y);
    if (y > 0) seed(x, y - 1); if (y < mh - 1) seed(x, y + 1);
  }
  const coverage = qt / (mw * mh);
  const usable = coverage >= 0.003 && coverage <= 0.92;
  return { mask, coverage, usable, reason: usable ? 'ok' : (coverage > 0.92 ? 'leak' : 'empty') };
}

// Match an Electron desktopCapturer source for a native capture layer.
// Window/game: exact HWND embedded in source id (window:0xHWND:0), then
// exact title among WINDOW sources only. Never fall back to a screen:
// that silently captured the whole desktop (own studio UI + target
// squeezed into the layer) when the HWND/title missed. Monitor: only
// screen sources, by display_id then index. No match -> null, caller
// surfaces "reselect" instead of showing the wrong capture.
function matchDesktopCaptureSource(sources, want = {}) {
  const list = Array.isArray(sources) ? sources : [];
  if (want.screen) {
    const screens = list.filter((s) => String(s?.id || '').startsWith('screen:'));
    if (want.displayId !== undefined && want.displayId !== null && String(want.displayId) !== '') {
      const byDisplay = screens.find((s) => String(s?.display_id ?? '') === String(want.displayId));
      if (byDisplay) return byDisplay;
    }
    if (screens.length && Number.isInteger(want.index)) return screens[want.index] || null;
    return screens[0] || null;
  }
  const windows = list.filter((s) => String(s?.id || '').startsWith('window:'));
  const rawHwnd = String(want.hwnd ?? '').trim();
  const hwnd = /^0x[0-9a-f]+$/i.test(rawHwnd) ? parseInt(rawHwnd, 16) : Number(rawHwnd) || 0;
  if (hwnd > 0) {
    // Electron desktopCapturer ids on Windows embed the HWND as a
    // DECIMAL segment (window:<hwnd>:0), not hex. Parse the segment
    // numerically (decimal or 0x-prefixed) and compare values.
    const byHwnd = windows.find((s) => {
      const seg = String(s?.id || '').split(':')[1] || '';
      const value = /^0x[0-9a-f]+$/i.test(seg) ? parseInt(seg, 16) : Number(seg) || 0;
      return value === hwnd;
    });
    if (byHwnd) return byHwnd;
  }
  const title = windowTitleKey(String(want.title || want.titleName || ''));
  if (title) {
    const byTitle = windows.filter((s) => windowTitleKey(String(s?.name || '')) === title);
    if (byTitle.length === 1) return byTitle[0];
    if (byTitle.length > 1) return null;
    // A saved HWND that no longer exists means the target window closed
    // or was recreated: a containment title match then risks capturing a
    // different window of the same app (white UI/icons instead of the
    // avatar). Only exact title may re-bind in that case; fuzzy drift
    // matching is reserved for targets saved without an HWND.
    if (hwnd > 0) return null;
    const fuzzy = windows.filter((s) => {
      const name = windowTitleKey(String(s?.name || ''));
      return name && (name.includes(title) || title.includes(name));
    });
    if (fuzzy.length === 1) return fuzzy[0];
  }
  return null;
}
// Capture/keying size for a chroma window layer: never process more
// pixels than the layer occupies on the live canvas (x1.25 headroom
// for a later resize). Full source-window frames (often 1366x768+)
// keyed/composited/copied through shared memory at stream FPS pinned
// CPU at 100% on the user's i5-10210U even with GPU keying (v1.6.34);
// the audience only ever sees the layer at its display size, so
// output quality is unchanged.
function computeCaptureKeySize(sourceW, sourceH, displayW, displayH) {
  const srcW = Math.max(16, Math.min(3840, Math.round(Number(sourceW) || 1280)));
  const srcH = Math.max(16, Math.min(2160, Math.round(Number(sourceH) || 720)));
  const dispW = Number(displayW) || 0;
  const dispH = Number(displayH) || 0;
  if (!(dispW > 0 && dispH > 0)) return { width: srcW, height: srcH };
  const scale = Math.min(1, (dispW * 1.25) / srcW, (dispH * 1.25) / srcH);
  if (scale >= 0.999) return { width: srcW, height: srcH };
  const even = (v) => { const n = Math.max(16, Math.round(v)); return n % 2 === 0 ? n : n + 1; };
  return { width: even(srcW * scale), height: even(srcH * scale) };
}
function buildCaptureKeyHtml(spec, sourceId = '', w = 3840, h = 2160, fps = 30) {
  return ['<!doctype html><html><head><meta charset="utf-8">',
    '<style>html,body{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:transparent}canvas{width:100%;height:100%;display:block}</style>',
    '</head><body><video id="s" autoplay muted playsinline style="display:none"></video><canvas id="k"></canvas><script>',
    'window.__ttlKeySource=document.getElementById("s");window.__ttlKeyCanvas=document.getElementById("k");',
    `window.__ttlKeySpec=${JSON.stringify({ ...(spec || {}), opaqueSource: true })};window.__ttlKeyIsVideo=true;`,
    'window.__ttlStartCapture=async(sourceId,w,h,fps)=>{try{const stream=await navigator.mediaDevices.getUserMedia({audio:false,video:{mandatory:{chromeMediaSource:"desktop",chromeMediaSourceId:sourceId,maxWidth:w||3840,maxHeight:h||2160,maxFrameRate:fps||30}}});window.__ttlKeySource.srcObject=stream;await window.__ttlKeySource.play().catch(()=>{});const t=Date.now()+6000;while(Date.now()<t){if(window.__ttlKeySource.videoWidth>=16)return{ok:true,width:window.__ttlKeySource.videoWidth,height:window.__ttlKeySource.videoHeight};await new Promise(r=>setTimeout(r,40));}return{ok:false,error:"capture timeout"};}catch(e){return{ok:false,error:String(e&&e.message||e)};}};',
    colorKeyPageScript(), sourceId ? `window.__ttlStartCapture(${JSON.stringify(sourceId)},${Math.round(w)||3840},${Math.round(h)||2160},${Math.round(fps)||30});` : '', '</script></body></html>'].join('\n');
}
function layerColorKeySpec(layer) {
  const filters = Array.isArray(layer?.filters) ? layer.filters : [];
  for (const f of filters) {
    const spec = normalizeColorKeySpec(f);
    if (spec) return spec;
  }
  return null;
}

// Alpha multiplier (0..1, before source alpha and opacity) for one RGB
// pixel under a normalized color-key spec. Mirrors the preview formula.
function colorKeyCoverage(r, g, b, spec) {
  const dr = (r - spec.keyColorRgb[0]) / 255;
  const dg = (g - spec.keyColorRgb[1]) / 255;
  const db = (b - spec.keyColorRgb[2]) / 255;
  const distance = Math.sqrt(dr * dr + dg * dg + db * db) * 1.4;
  const edge = distance - spec.similarity * 0.01;
  if (edge <= 0) return 0;
  if (!(spec.smoothness > 0)) return 1;
  return Math.min(1, edge / (spec.smoothness * 0.01));
}

// In-place RGB-distance keying of a BGRA bitmap (Electron NativeImage
// order), used by the browser-source paint path where no WebGL page of
// ours renders the content. Returns the number of fully keyed pixels.
// Fast path: pixels beyond similarity+smoothness with no contrast /
// brightness trim are left untouched without a sqrt.
function applyColorKeyToBgra(buffer, width, height, spec) {
  const w = Math.floor(Number(width) || 0);
  const h = Math.floor(Number(height) || 0);
  if (!buffer || w <= 0 || h <= 0 || !spec) return 0;
  const byteLen = Math.min(buffer.length, w * h * 4);
  const [kr, kg, kb] = spec.keyColorRgb;
  const sim = spec.similarity * 0.01;
  const smooth = spec.smoothness * 0.01;
  const opacity = spec.opacity * 0.01;
  const trim = spec.contrast !== 0 || spec.brightness !== 0;
  const contrastMul = 1 + spec.contrast * 0.01;
  const brightnessAdd = spec.brightness * 2.55;
  // Integer squared RGB distance thresholds (distance = sqrt(d2)/255*1.4):
  // beyond fullD2 coverage is exactly 1, at/under keyD2 it is exactly 0,
  // sqrt is only paid inside the soft-edge band between them.
  const fullD = ((sim + smooth) / 1.4) * 255;
  const fullD2 = fullD * fullD;
  const keyD = (sim / 1.4) * 255;
  const keyD2 = keyD * keyD;
  let keyed = 0;
  for (let i = 0; i + 3 < byteLen; i += 4) {
    const a = buffer[i + 3];
    if (a === 0) continue;
    const b = buffer[i];
    const g = buffer[i + 1];
    const r = buffer[i + 2];
    const dr = r - kr;
    const dg = g - kg;
    const db = b - kb;
    const d2 = dr * dr + dg * dg + db * db;
    if (d2 >= fullD2 && opacity >= 1 && !trim) continue;
    if (d2 <= keyD2) {
      buffer[i] = 0;
      buffer[i + 1] = 0;
      buffer[i + 2] = 0;
      buffer[i + 3] = 0;
      keyed += 1;
      continue;
    }
    const edge = (Math.sqrt(d2) / 255) * 1.4 - sim;
    const coverage = smooth > 0 ? Math.min(1, edge / smooth) : 1;
    buffer[i + 3] = Math.round(a * coverage * opacity);
    if (trim) {
      buffer[i] = Math.max(0, Math.min(255, Math.round((b - 127.5) * contrastMul + 127.5 + brightnessAdd)));
      buffer[i + 1] = Math.max(0, Math.min(255, Math.round((g - 127.5) * contrastMul + 127.5 + brightnessAdd)));
      buffer[i + 2] = Math.max(0, Math.min(255, Math.round((r - 127.5) * contrastMul + 127.5 + brightnessAdd)));
    }
  }
  return keyed;
}

// Shared WebGL1 fragment shader for the Chromium color-key pages (media
// file, image, camera). Same formula as colorKeyCoverage / the preview;
// output is premultiplied to match the transparent capture window.
const COLOR_KEY_FRAGMENT_SHADER = [
  'precision mediump float;',
  'varying vec2 vUv;',
  'uniform sampler2D uTex;',
  'uniform sampler2D uMask;',
  'uniform float uUseMask;',
  'uniform vec3 uKeyColor;',
  'uniform float uSimilarity;',
  'uniform float uSmoothness;',
  'uniform float uOpacity;',
  'uniform float uContrast;',
  'uniform float uBrightness;',
  'uniform float uSpill;',
  'uniform float uOpaqueSource;',
  'uniform float uGamma;',
  'void main() {',
  '  vec4 c = texture2D(uTex, vUv);',
  '  float distance = length(c.rgb - uKeyColor) * 1.4;',
  '  float edge = distance - uSimilarity;',
  '  float coverage = edge <= 0.0 ? 0.0',
  '    : (uSmoothness > 0.0 ? min(1.0, edge / uSmoothness) : 1.0);',
  '  if (uUseMask > 0.5) coverage = 1.0 - texture2D(uMask, vUv).r;',
  // Capture/camera/video frames are opaque even when the texture alpha
  // channel reads 0 (desktop capture); only still images keep source alpha.
  '  float srcAlpha = uOpaqueSource > 0.5 ? 1.0 : c.a;',
  '  float alpha = srcAlpha * coverage * uOpacity;',
  '  vec3 rgb = (c.rgb - 0.5) * (1.0 + uContrast) + 0.5 + uBrightness;',
  // Spill reduction: desaturate pixels still close to the key color so
  // key tint on hair/shoulders cleans up. It never removes background;
  // similarity does that, smoothness only softens the cut edge.
  '  float spillAmt = uSpill * (1.0 - smoothstep(0.0, 0.35, edge));',
  '  float lum = dot(rgb, vec3(0.299, 0.587, 0.114));',
  '  rgb = mix(rgb, vec3(lum), clamp(spillAmt, 0.0, 1.0) * 0.7);',
  // Gamma (OBS chroma key has it too): same exponent as local preview.
  '  rgb = pow(clamp(rgb, 0.0, 1.0), vec3(1.0 + uGamma));',
  '  gl_FragColor = vec4(clamp(rgb, 0.0, 1.0) * alpha, alpha);',
  '}',
].join('\n');

// JS for a color-key page: wires a <video>/<img> element to a WebGL
// canvas, redraws per video frame (requestVideoFrameCallback when
// available, rAF otherwise), and exposes __ttlSetColorKey(spec) so
// slider changes update uniforms without recreating the source.
// Expects globals: __ttlKeySource (element), __ttlKeyCanvas,
// __ttlKeySpec (normalized spec), __ttlKeyIsVideo (bool).
function colorKeyPageScript() {
  return [
    '(() => {',
    '  const src = window.__ttlKeySource;',
    '  const canvas = window.__ttlKeyCanvas;',
    '  let spec = window.__ttlKeySpec;',
    '  const gl = canvas.getContext("webgl", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false, stencil: false, preserveDrawingBuffer: false, powerPreference: "low-power" });',
    '  if (!gl) { window.__ttlKeyError = "webgl unavailable"; return; }',
    '  const compile = (type, text) => {',
    '    const sh = gl.createShader(type);',
    '    gl.shaderSource(sh, text); gl.compileShader(sh);',
    '    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh) || "shader");',
    '    return sh;',
    '  };',
    '  let prog;',
    '  try {',
    '    prog = gl.createProgram();',
    '    gl.attachShader(prog, compile(gl.VERTEX_SHADER,',
    '      "attribute vec2 aPos; varying vec2 vUv;" +',
    '      "void main(){ vUv = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);" +',
    '      " gl_Position = vec4(aPos, 0.0, 1.0); }"));',
    `    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, ${JSON.stringify(COLOR_KEY_FRAGMENT_SHADER)}));`,
    '    gl.linkProgram(prog);',
    '    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog) || "link");',
    '  } catch (e) { window.__ttlKeyError = String((e && e.message) || e); return; }',
    '  gl.useProgram(prog);',
    '  const buf = gl.createBuffer();',
    '  gl.bindBuffer(gl.ARRAY_BUFFER, buf);',
    '  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, 1,1]), gl.STATIC_DRAW);',
    '  const aPos = gl.getAttribLocation(prog, "aPos");',
    '  gl.enableVertexAttribArray(aPos);',
    '  gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0);',
    '  const tex = gl.createTexture();',
    '  gl.bindTexture(gl.TEXTURE_2D, tex);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);',
    '  const uni = {};',
    '  for (const name of ["uTex","uMask","uUseMask","uKeyColor","uSimilarity","uSmoothness","uOpacity","uContrast","uBrightness","uSpill","uOpaqueSource","uGamma"]) {',
    '    uni[name] = gl.getUniformLocation(prog, name);',
    '  }',
    '  gl.uniform1i(uni.uTex, 0);',
    '  gl.uniform1i(uni.uMask, 1);',
    '  gl.uniform1f(uni.uUseMask, 0);',
    // Connected-background keying for ANY key color: only key-colored
    // pixels connected to the frame border are removed, so same-colored
    // interior survives. Low-res CPU flood fill throttled to ~15 Hz,
    // mask upscaled with linear filtering for a soft edge. The pure
    // computeConnectedKeyMask (unit-tested in Node) guards against a
    // leaked/all-key mask blanking the subject: unusable masks fall
    // back to per-pixel RGB-distance keying in the shader.
    '  const computeConnectedKeyMask = ' + computeConnectedKeyMask.toString() + ';',
    '  const maskTex = gl.createTexture();',
    '  gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, maskTex);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);',
    '  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);',
    '  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0,0,0,255]));',
    '  gl.activeTexture(gl.TEXTURE0);',
    '  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);',
    '  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);',
    '  const maskCanvas = document.createElement("canvas");',
    '  const maskCtx = maskCanvas.getContext("2d", { willReadFrequently: true });',
    '  let maskAt = 0;',
    '  const updateMask = (w, h) => {',
    '    if (!spec || !spec.keyColorRgb || !maskCtx) { gl.uniform1f(uni.uUseMask, 0); return; }',
    '    const now = performance.now(); if (now - maskAt < 400) return; maskAt = now;',
    '    const scale = Math.min(1, 192 / Math.max(w, h));',
    '    const mw = Math.max(2, Math.round(w * scale)), mh = Math.max(2, Math.round(h * scale));',
    '    if (maskCanvas.width !== mw || maskCanvas.height !== mh) { maskCanvas.width = mw; maskCanvas.height = mh; }',
    // copy (not source-over): the previous mask frame must not bleed
    // into this readback when the source alpha is below opaque.
    '    try { maskCtx.globalCompositeOperation = "copy"; maskCtx.drawImage(src, 0, 0, mw, mh); maskCtx.globalCompositeOperation = "source-over"; } catch (e) { gl.uniform1f(uni.uUseMask, 0); return; }',
    '    let data; try { data = maskCtx.getImageData(0, 0, mw, mh).data; } catch (e) { gl.uniform1f(uni.uUseMask, 0); return; }',
    '    const result = computeConnectedKeyMask(data, mw, mh, spec);',
    '    if (!result.usable) { gl.uniform1f(uni.uUseMask, 0); return; }',
    '    const out = new Uint8ClampedArray(mw * mh * 4);',
    '    for (let i = 0; i < mw * mh; i++) { const v = result.mask[i] ? 255 : 0; out[i*4] = v; out[i*4+3] = 255; }',
    '    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, maskTex);',
    '    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, mw, mh, 0, gl.RGBA, gl.UNSIGNED_BYTE, out);',
    '    gl.activeTexture(gl.TEXTURE0);',
    '    gl.uniform1f(uni.uUseMask, 1);',
    '  };',
    '  const applySpec = () => {',
    '    if (!spec) return;',
    '    const rgb = spec.keyColorRgb || [0, 0, 0];',
    '    gl.uniform3f(uni.uKeyColor, rgb[0] / 255, rgb[1] / 255, rgb[2] / 255);',
    '    gl.uniform1f(uni.uSimilarity, (Number(spec.similarity) || 0) * 0.01);',
    '    gl.uniform1f(uni.uSmoothness, (Number(spec.smoothness) || 0) * 0.01);',
    '    gl.uniform1f(uni.uOpacity, (spec.opacity === undefined ? 100 : Number(spec.opacity)) * 0.01);',
    '    gl.uniform1f(uni.uContrast, (Number(spec.contrast) || 0) * 0.01);',
    '    gl.uniform1f(uni.uBrightness, (Number(spec.brightness) || 0) * 0.01);',
    '    gl.uniform1f(uni.uSpill, (Number(spec.spill) || 0) * 0.01);',
    '    gl.uniform1f(uni.uOpaqueSource, spec.opaqueSource ? 1 : 0);',
    '    gl.uniform1f(uni.uGamma, (Number(spec.gamma) || 0) * 0.01);',
    '  };',
    '  applySpec();',
    '  let texW = 0, texH = 0;',
    '  let lastDraw = 0;',
    '  const draw = () => {',
    '    const tNow = performance.now(); if (tNow - lastDraw < 33) return true; lastDraw = tNow;',
    '    const w = src.videoWidth || src.naturalWidth || 0;',
    '    const h = src.videoHeight || src.naturalHeight || 0;',
    '    if (w < 2 || h < 2) return false;',
    '    if (canvas.width !== w || canvas.height !== h) {',
    '      canvas.width = w; canvas.height = h;',
    '      gl.viewport(0, 0, w, h);',
    '    }',
    '    gl.bindTexture(gl.TEXTURE_2D, tex);',
    '    if (texW === w && texH === h) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, src);',
    '    else { gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, src); texW = w; texH = h; }',
    '    updateMask(w, h);',
    '    gl.clearColor(0, 0, 0, 0);',
    '    gl.clear(gl.COLOR_BUFFER_BIT);',
    '    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);',
    '    return true;',
    '  };',
    '  window.__ttlSetColorKey = (next) => {',
    '    if (next && typeof next === "object") { spec = { ...next, opaqueSource: next.opaqueSource === undefined ? Boolean(spec && spec.opaqueSource) : next.opaqueSource }; applySpec(); draw(); }',
    '  };',
    '  window.__ttlKeyDraw = draw;',
    '  if (window.__ttlKeyIsVideo) {',
    '    const loop = () => {',
    '      if (src.requestVideoFrameCallback) src.requestVideoFrameCallback(() => { draw(); loop(); });',
    '      else requestAnimationFrame(() => { draw(); loop(); });',
    '    };',
    '    loop();',
    '  }',
    '})();',
  ].join('\n');
}

// Standalone transparent page keying one local media file (video) or
// image. The file itself is served by the bridge over 127.0.0.1 with
// Range support; mediaUrl is that tokenized path. Video is muted: the
// capture path carries no audio, and an unmuted page would play on the
// host speakers instead of the stream.
function buildColorKeyMediaHtml(spec, { mediaUrl, isVideo, loop, animated } = {}) {
  const safeSpec = spec && typeof spec === 'object' ? { ...spec, opaqueSource: Boolean(isVideo) } : {};
  const sourceTag = isVideo
    ? `<video id="s" src="${mediaUrl}" autoplay muted playsinline${loop ? ' loop' : ''} style="display:none"></video>`
    : `<img id="s" src="${mediaUrl}" style="display:none">`;
  return [
    '<!doctype html><html><head><meta charset="utf-8">',
    '<style>html,body{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:transparent}canvas{width:100%;height:100%;display:block}</style>',
    `</head><body>${sourceTag}<canvas id="k"></canvas><script>`,
    `window.__ttlKeySource = document.getElementById("s");`,
    'window.__ttlKeyCanvas = document.getElementById("k");',
    `window.__ttlKeySpec = ${JSON.stringify(safeSpec)};`,
    `window.__ttlKeyIsVideo = ${isVideo || animated ? 'true' : 'false'};`,
    `window.__ttlKeyIsMediaVideo = ${isVideo ? 'true' : 'false'};`,
    'window.__ttlWaitReady = () => new Promise((resolve) => {',
    '  const src = window.__ttlKeySource;',
    '  const done = (ok, error) => resolve({',
    '    ok, error: error || window.__ttlKeyError || "",',
    '    width: src.videoWidth || src.naturalWidth || 0,',
    '    height: src.videoHeight || src.naturalHeight || 0,',
    '  });',
    '  if (window.__ttlKeyError) { done(false); return; }',
    '  const ready = () => {',
    '    if (window.__ttlKeyIsMediaVideo) { src.play().catch(() => {}); }',
    '    if (window.__ttlKeyDraw) window.__ttlKeyDraw();',
    '    done(true);',
    '  };',
    '  if (window.__ttlKeyIsMediaVideo) {',
    '    if (src.readyState >= 2 && src.videoWidth >= 2) { ready(); return; }',
    '    src.addEventListener("loadeddata", ready, { once: true });',
    '    src.addEventListener("error", () => done(false, "media decode failed"), { once: true });',
    '  } else {',
    '    if (src.complete && src.naturalWidth >= 2) { ready(); return; }',
    '    src.addEventListener("load", ready, { once: true });',
    '    src.addEventListener("error", () => done(false, "image load failed"), { once: true });',
    '  }',
    '});',
    colorKeyPageScript(),
    '</script></body></html>',
  ].join('\n');
}

// Background blur is not a MediaSDK visual filter; it is rendered in the
// Chromium camera page with person segmentation (see buildCameraCaptureHtml).
function layerBackgroundBlurAmount(layer) {
  const filters = Array.isArray(layer?.filters) ? layer.filters : [];
  const f = filters.find(
    (x) => x && String(x.kind || '').toLowerCase() === 'background_blur' && x.enabled !== false
  );
  if (!f) return 0;
  const amt = Number(f.blurAmount);
  return Number.isFinite(amt) ? Math.max(0, Math.min(40, amt)) : 18;
}

function buildVisualFilterPayload(spec) {
  if (!spec || typeof spec !== 'object') return null;
  const kind = String(spec.kind || '').trim().toLowerCase();
  const enable = spec.enabled !== false;

  if (kind === 'chroma_key') {
    // Achromatic keys are RGB-keyed by the bridge (Chromium WebGL /
    // bitmap pass) or dropped for native capture sources; the MediaSDK
    // chroma filter cannot express them (see normalizeColorKeySpec).
    if (normalizeColorKeySpec(spec)) return null;
    const color = Math.round(clampFinite(spec.color ?? 0x00ff00, 0, 0xffffff, 0x00ff00));
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_CHROMA_KEY,
      visualFilter: {
        enable,
        chromaKeyFilter: {
          color,
          similarity: clampFinite(spec.similarity, 0, 100, 14),
          smoothness: clampFinite(spec.smoothness, 0, 100, 5),
          spill: clampFinite(spec.spill, 0, 100, 10),
          opacity: clampFinite(spec.opacity, 0, 100, 100),
          gamma: clampFinite(spec.gamma, -100, 100, 0),
          contrast: clampFinite(spec.contrast, -100, 100, 0),
          brightness: clampFinite(spec.brightness, -100, 100, 0),
        },
      },
    };
  }

  if (kind === 'color_correction') {
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_COLOR_ADJUST,
      visualFilter: {
        enable,
        colorAdjustFilter: {
          gamma: clampFinite(spec.gamma, -100, 100, 0),
          brightness: clampFinite(spec.brightness, -100, 100, 0),
          contrast: clampFinite(spec.contrast, -100, 100, 0),
          saturation: clampFinite(spec.saturation, -100, 100, 0),
          hueShift: clampFinite(spec.hueShift, -180, 180, 0),
          opacity: clampFinite(spec.opacity, 0, 100, 100),
          addColor: 0,
          mulColor: 0xffffff,
        },
      },
    };
  }

  if (kind === 'sharpen') {
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_SHARPNESS,
      visualFilter: {
        enable,
        sharpnessFilter: {
          sharpness: clampFinite(spec.sharpness, 0, 1, 0.08),
        },
      },
    };
  }

  if (kind === 'rounded_corners') {
    const r = clampFinite(spec.radius, 0, 500, 24);
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_CORNER,
      visualFilter: {
        enable,
        cornerFilter: {
          cornerInfo: { left: r, top: r, right: r, bottom: r },
          fixedRadius: true,
          referenceBorderWidth: false,
        },
      },
    };
  }

  if (kind === 'border') {
    const rgb = Math.max(0, Math.min(0xffffff, Math.round(Number(spec.color ?? 0xffffff) || 0xffffff)));
    const r = ((rgb >> 16) & 0xff) / 255;
    const g = ((rgb >> 8) & 0xff) / 255;
    const b = (rgb & 0xff) / 255;
    const a = clampFinite(spec.opacity, 0, 100, 100) / 100;
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_EDGE,
      visualFilter: {
        enable,
        edgeFilter: {
          edgeColor: { left: r, top: g, right: b, bottom: a },
          edgeWidth: clampFinite(spec.width, 0, 64, 4),
        },
      },
    };
  }

  if (kind === 'background_blur') {
    return null; // handled by the Chromium camera segmentation path
  }

  if (kind === 'apply_lut') {
    const filePath = String(spec.filePath || '').trim();
    if (!filePath) return null;
    return {
      filterType: VISUAL_FILTER_TYPE.VISUAL_FILTER_COLOR_LUT,
      visualFilter: {
        enable,
        colorLutFilter: {
          filePath,
          amount: clampFinite(spec.amount, 0, 1, 1),
          passThroughAlpha: Boolean(spec.passThroughAlpha),
        },
      },
    };
  }

  return null;
}


// Verified against ls_base.DShow in mediasdk_proto.json (1.41.2):
// fields: 1=id, 2=name, 3=exe (optional), 4=boxId (optional), 5=deviceTransportType.
function sanitizeCameraDevice(dev = {}) {
  const rawId = typeof dev?.id === 'string' ? dev.id.trim() : '';
  let rawName = typeof dev?.name === 'string' ? dev.name.trim() : '';
  // OBS dshow_input stores video_device_id as "Device Name:\\?\usb#..." or "Device Name:@device:..."
  if (!rawName && rawId) {
    const obsSep = rawId.indexOf(':\\\\?\\');
    const devSep = rawId.indexOf(':@device:');
    const cut = obsSep > 0 ? obsSep : devSep > 0 ? devSep : -1;
    if (cut > 0) {
      rawName = rawId.slice(0, cut).trim();
    }
  }
  const out = {
    id: rawId,
    name: rawName,
  };
  if (typeof dev?.exe === 'string' && dev.exe.trim()) {
    out.exe = dev.exe.trim();
  }
  if (typeof dev?.boxId === 'string' && dev.boxId.trim()) {
    out.boxId = dev.boxId.trim();
  }
  if (typeof dev?.deviceTransportType === 'string' && dev.deviceTransportType.trim()) {
    out.deviceTransportType = dev.deviceTransportType.trim();
  }
  return out;
}

// Re-match a saved or OBS-imported camera payload against live ls_camera.EnumInputs devices so
// moving a USB camera to a different port or importing a scene by camera name still opens cleanly.
function resolveLiveCameraDevice(payload = {}, liveDevices = []) {
  const wanted = sanitizeCameraDevice(payload);
  const list = Array.isArray(liveDevices)
    ? liveDevices.map(sanitizeCameraDevice).filter((d) => d.id || d.name)
    : [];
  if (list.length === 0) {
    return wanted;
  }
  if (wanted.id) {
    const exactId = list.find((d) => d.id === wanted.id);
    if (exactId) return exactId;
    const lowId = wanted.id.toLowerCase();
    const ciId = list.find((d) => d.id.toLowerCase() === lowId);
    if (ciId) return ciId;
  }
  if (wanted.name) {
    const exactName = list.find((d) => d.name === wanted.name);
    if (exactName) return exactName;
    const lowName = wanted.name.toLowerCase();
    const ciName = list.find((d) => d.name.toLowerCase() === lowName);
    if (ciName) return ciName;
    const partial = list.find((d) => {
      const dn = d.name.toLowerCase();
      return dn && (dn.includes(lowName) || lowName.includes(dn));
    });
    if (partial) return partial;
  }
  if (!wanted.id && list.length === 1) {
    return list[0];
  }
  return wanted;
}

// Verified against ls_basicenum.AV_CAPTURE_PRESET in mediasdk_proto.json (1.41.2):
// 0=Unknown, 1=3840x2160, 2=1920x1080, 3=1280x720, 4=960x540, 5=640x480, 6=352x288, 7=320x240, 8=High.
function cameraPresetForSize(width, height) {
  const w = Math.abs(Number(width) || 0);
  const h = Math.abs(Number(height) || 0);
  const longSide = Math.max(w, h);
  const shortSide = Math.min(w, h);
  if (longSide >= 3200 || shortSide >= 1800) return 1;
  if (longSide >= 1600 || shortSide >= 900) return 2;
  if (longSide >= 1100 || shortSide >= 650) return 3;
  if (longSide >= 850 || shortSide >= 500) return 4;
  if (longSide >= 560 || shortSide >= 420) return 5;
  if (longSide >= 340 && shortSide >= 270) return 6;
  if (longSide >= 240) return 7;
  return 8;
}

// Tie-breaker bonus for standard DirectShow camera pixel formats (ls_basicenum.VIDEO_PIXEL_FORMAT):
// 3=NV12, 6=YUY2, 13=MJPEG, 5=UYVY, 1=I420.
function cameraPixelFormatTiePenalty(fmt) {
  switch (Number(fmt) || 0) {
    case 3: // NV12
    case 6: // YUY2
    case 13: // MJPEG
      return 0;
    case 5: // UYVY
    case 1: // I420
    case 2: // YV12
      return 0.002;
    default:
      return 0.005;
  }
}

// Verified against ls_basicenum.CREATE_SOURCE_FAILED_REASON in mediasdk_proto.json (1.41.2):
// 0=CREATE_NOT_FAIL, 1=CREATE_INIT_FAIL, 2=CREATE_ALLOCATE_FAIL, 3=CREATE_EFFECT_NOT_SUPPORT_FAIL,
// 4=CREATE_START_FAIL, 5=CREATE_VISUAL_NOT_FIND, 6=CREATE_MODEL_NOT_FIND, 7=CREATE_PENDING.
function describeCameraCreateFailure(res, hadEnumeratedFormats = true) {
  const reason = Number(res?.reason ?? 0);
  if (reason === 5) {
    return 'Camera not found. Reconnect the camera or reselect it in Properties.';
  }
  if (reason === 3) {
    return 'Camera filter failed to initialize. Restart TikTok Rust Lite and try again.';
  }
  if (!hadEnumeratedFormats || reason === 4 || reason === 1) {
    return 'Camera is busy or blocked. Close other camera apps (OBS, browser, Discord), enable Windows Camera Privacy, and try again.';
  }
  return 'Could not open camera. Close other camera apps and try again.';
}

// MediaSDK 1.41.2 ls_camera.CreateParam requires DShow + VideoCaptureFormat.
// Normalizes DirectShow virtual camera quirks (AvgTimePerFrame=0 -> rate=0, swapped Min/MaxFrameInterval,
// negative top-down RGB biHeight) and provides an AV_CAPTURE_PRESET fallback when EnumFormats is empty
// so pins without IAMStreamConfig::GetStreamCaps can still negotiate their default media type in Create.
function buildCameraCreateParam(layer = {}, formats = [], resolvedDevice = null) {
  const width = Math.max(160, Math.round(Number(layer.sourceWidth) || 1280));
  const height = Math.max(120, Math.round(Number(layer.sourceHeight) || 720));
  const fps = Math.max(5, Math.min(120, Number(layer.cameraFps) || 30));
  const videoDevice = resolvedDevice
    ? sanitizeCameraDevice(resolvedDevice)
    : sanitizeCameraDevice(layer.payload || {});

  let best = null;
  let bestCost = Infinity;
  for (const mode of formats || []) {
    if (!mode || typeof mode !== 'object') continue;
    const w = Math.abs(Number(mode.size?.x) || 0);
    const h = Math.abs(Number(mode.size?.y) || 0);
    if (!(w > 0 && h > 0)) continue;

    const rawRate = Number(mode.rate) > 0 ? Number(mode.rate) : 0;
    const rawMin = Number(mode.minRate) > 0 ? Number(mode.minRate) : 0;
    const rawMax = Number(mode.maxRate) > 0 ? Number(mode.maxRate) : 0;
    const positiveRates = [rawRate, rawMin, rawMax].filter((r) => Number.isFinite(r) && r > 0);

    let rate;
    let minRate;
    let maxRate;
    if (positiveRates.length > 0) {
      minRate = rawMin > 0 || rawMax > 0 ? Math.min(...positiveRates) : rawRate;
      maxRate = Math.max(...positiveRates);
      if (rawMax > 0 && rawMin === 0) {
        minRate = 0;
      }
      rate = Math.min(maxRate, Math.max(minRate > 0 ? minRate : Math.min(fps, maxRate), fps));
    } else {
      // DirectShow virtual cameras / VFR output pins often omit AvgTimePerFrame (all rates = 0).
      rate = fps;
      minRate = 0;
      maxRate = fps;
    }

    // A 60 fps request should favor 720p60 over 1080p30, without penalizing 59.94 heavily.
    const cost =
      Math.abs(w / width - 1) +
      Math.abs(h / height - 1) +
      2 * Math.abs((w * height) / (h * width) - 1) +
      2 * Math.max(0, 1 - rate / fps) +
      Math.abs(rate / fps - 1) * 0.25 +
      cameraPixelFormatTiePenalty(mode.format);
    if (cost < bestCost) {
      bestCost = cost;
      const next = {
        ...mode,
        size: { x: w, y: h },
        rate,
      };
      if (mode.format !== undefined) {
        next.format =
          Number.isInteger(Number(mode.format)) && Number(mode.format) >= 0 ? Number(mode.format) : 0;
      }
      if (
        mode.minRate !== undefined &&
        mode.maxRate !== undefined &&
        Number(mode.minRate) > Number(mode.maxRate) &&
        Number(mode.maxRate) > 0
      ) {
        next.minRate = minRate;
        next.maxRate = maxRate;
      } else if (positiveRates.length === 0 && (mode.minRate !== undefined || mode.maxRate !== undefined)) {
        next.minRate = 0;
        next.maxRate = rate;
      }
      best = next;
    }
  }

  if (!best) {
    // Verified in dshow_visual_source.dll FindMatchingStreamCaps (0x1800395c6): format=0
    // (PIXEL_FORMAT_UNKNOWN) never matches GuidToMediaSdkPixelFormat, so default to NV12 (3).
    return {
      videoDevice,
      videoCapFormat: {
        format: 3,
        size: { x: width, y: height },
        rate: fps,
        minRate: 0,
        maxRate: fps,
      },
      preset: cameraPresetForSize(width, height),
      limitFps: fps,
      enableCaptureAudio: false,
    };
  }
  return {
    videoDevice,
    videoCapFormat: best,
    limitFps: Math.min(fps, best.rate > 0 ? best.rate : fps),
    enableCaptureAudio: false,
  };
}

function shouldRestartMediaOnActive(layer) {
  if (!layer || typeof layer !== 'object') return false;
  const payload = layer.payload && typeof layer.payload === 'object' ? layer.payload : null;
  return (
    layer.mediaRestartOnActive === true ||
    Boolean(payload && (payload.restartOnActive === true || payload.mediaRestartOnActive === true))
  );
}

function isAnimatedTextLayer(layer = {}) {
  if (!layer || typeof layer !== 'object') return false;
  if (layer.animatedText === true) return true;
  // Defensive: a generated text GIF that lost its flag (older saved
  // scene / hand-edited payload) must still loop like animated text.
  const filePath = String(layer.mediaPath || layer.payload?.path || layer.imagePath || '');
  return /(^|[\\/])text_[^\\/]+\.gif$/i.test(filePath.trim());
}

function isGifMediaLayer(layer = {}) {
  const filePath = String(layer.mediaPath || layer.payload?.path || layer.imagePath || '').trim();
  return /\.gif(?:[?#].*)?$/i.test(filePath);
}

function buildFavCreateParam(layer = {}) {
  const filePath = String(layer.mediaPath || layer.payload?.path || layer.imagePath || '').trim();
  const animatedText = isAnimatedTextLayer(layer);
  const gif = isGifMediaLayer(layer);
  // Animated text is a silent looping GIF generated by the editor, not
  // user media: a media Loop=off / hardware-decode / volume setting
  // carried on the layer must never stop it after one pass, fail its
  // decode, or give it an audible audio track. Force loop + software
  // decode + mute for every motion (scroll/fade/pulse/blink/bounce).
  const loop = animatedText ? true : layer.mediaLoop !== false;
  // A GIF has no hardware-decodable video stream and no audio track:
  // asking ls_fav for hard decode can fail the whole create, and an
  // unmuted audio setting on a silent file is meaningless. Force
  // software decode + mute for GIFs (loop still follows the layer).
  const hardDecode = animatedText || gif ? false : layer.mediaHardDecode !== false;
  const restart = animatedText ? false : shouldRestartMediaOnActive(layer);
  const volume = animatedText || gif
    ? 0
    : clampFinite(layer.mediaVolume !== undefined ? layer.mediaVolume : 1, 0, 2, 1);
  const mute = animatedText || gif ? true : Boolean(layer.mediaMuted);
  const mtRaw = Number(layer.payload?.monitorType);
  const monitorType = Number.isInteger(mtRaw) && mtRaw >= 1 && mtRaw <= 3 ? mtRaw : 1;
  return {
    materialParam: {
      path: filePath,
      loop,
    },
    enableHardDecode: hardDecode,
    restartWhenBecomeActive: restart,
    audioTrack: 1, // AUDIO_TRACK_0
    audioSetting: {
      volume,
      mute,
      syncOffset: 0,
      downMixMono: false,
      balanceing: 0.5,
      monitorType,
    },
  };
}

// Verified against 71972.3e6d1e71.js (STREAM_RECORD_FFMPEG = 2, START_RECORD = 1)

function buildCanvasTransitionFilterPayload({ kind = 'cut', durationMs = 300, direction = 0, color = 0 } = {}) {
  const norm = String(kind || 'cut').trim().toLowerCase();
  const dur = Math.max(50, Math.min(5000, Math.round(Number(durationMs) || 300)));
  const dir = [0, 1, 2, 3].includes(Number(direction)) ? Number(direction) : 0;
  if (norm === 'cut' || norm === 'none') {
    return null;
  }
  if (norm === 'fade') {
    return {
      filterType: 1, // CANVAS_FILTER_TRANSITION
      canvasFilter: {
        enable: true,
        transitionFilter: {
          transitionType: 4, // TRANSITION_TYPE_FADE
          durationMs: dur,
          fadeTransition: { function: 3 },
        },
      },
    };
  }
  if (norm === 'slide') {
    return {
      filterType: 1,
      canvasFilter: {
        enable: true,
        transitionFilter: {
          transitionType: 1, // TRANSITION_TYPE_SLIDE
          durationMs: dur,
          slideTransition: { direction: dir, function: 3 },
        },
      },
    };
  }
  if (norm === 'swipe') {
    return {
      filterType: 1,
      canvasFilter: {
        enable: true,
        transitionFilter: {
          transitionType: 2, // TRANSITION_TYPE_SWIPE
          durationMs: dur,
          swipeTransition: { direction: dir, swipeType: 0, function: 3 },
        },
      },
    };
  }
  if (norm === 'fade_to_color' || norm === 'fade2color') {
    return {
      filterType: 1,
      canvasFilter: {
        enable: true,
        transitionFilter: {
          transitionType: 5, // TRANSITION_TYPE_FADE2COLOR
          durationMs: dur,
          fade2colorTransition: {
            color: Math.max(0, Math.min(0xffffff, Math.round(Number(color) || 0))),
            middleProgress: 0.5,
            function: 3,
          },
        },
      },
    };
  }
  return null;
}

function shouldUseMediaSdkSceneTransition({
  fromClientSceneId = '',
  toClientSceneId = '',
  fromLayoutMode = 0,
  toLayoutMode = 0,
  usingLayoutScene = false,
  hasActiveCanvas = false,
  transition = null,
} = {}) {
  if (!usingLayoutScene || !hasActiveCanvas) {
    return false;
  }
  const fromId = String(fromClientSceneId || '').trim();
  const toId = String(toClientSceneId || '').trim();
  if (!fromId || !toId || fromId === toId) {
    return false;
  }
  if (Number(fromLayoutMode) !== Number(toLayoutMode)) {
    return false;
  }
  return buildCanvasTransitionFilterPayload(transition || {}) !== null;
}

function shouldPreserveOutgoingCanvas({
  isStreaming = false,
  activeStreamId = null,
  isRecording = false,
  activeRecordStreamId = null,
  hasLiveClonable = false,
} = {}) {
  return Boolean(
    isStreaming ||
      activeStreamId ||
      isRecording ||
      activeRecordStreamId ||
      hasLiveClonable
  );
}

function orderVisualIdsTopToBottom(bottomToTopIds) {
  if (!Array.isArray(bottomToTopIds)) return [];
  return [...bottomToTopIds].reverse();
}


// 1.41.2 8504.a255e9e0.js (fo): CreateScene reserves both slots even
// for one output. The unused slot is the string "0", not a valid canvas.
function layoutCanvasId(scene, layoutMode) {
  const id = scene?.canvasIds?.[layoutMode === 1 ? 1 : 0];
  return id && id !== '0' ? id : null;
}

// Verified against ls_state.CASTMATE_EVENT_TYPE in mediasdk_proto.json (1.41.2),
// official BytelinkVisual (50362.1e1a3cba.js module 512763), and qcast.dll (0x0059d0):
// 0=CLOSE, 1=FIRSTFRAME, 2=CONNECTED, 3=DISCONNECTED, 4=PLUGIN, 5=PLUGOUT,
// 6=CASTMATE_EVENT (eventCode 308 carries JSON { dev_model, os_version }),
// 7=ONERROR, 8=ONSDKERROR.
function parseCastMateEventPayload(event = {}) {
  const code = Number(event?.castmateEvent);
  const eventCode = Number(event?.eventCode ?? 0) || 0;
  const protocol = Number(event?.protocol ?? 0);
  if (code === 1) {
    return { state: 'streaming', protocol, eventCode };
  }
  if (code === 2 || code === 4) {
    return { state: 'connected', protocol, eventCode };
  }
  if (code === 0 || code === 3 || code === 5) {
    return { state: 'waiting', protocol, eventCode };
  }
  if (code === 6) {
    if (eventCode === 104) {
      return { state: 'waiting', protocol, eventCode };
    }
    if (eventCode === 204) {
      return {
        state: 'error',
        protocol,
        eventCode,
        reason: 'usb_driver',
        message: 'Install USB driver in Extension Hub, then reconnect phone.',
      };
    }
    if (eventCode === 307) {
      return {
        state: 'waiting_video',
        protocol,
        eventCode,
        reason: 'approve_phone',
        message: 'Approve screen cast on phone',
      };
    }
    let deviceModel = '';
    const rawMsg = typeof event?.msg === 'string' ? event.msg.trim() : '';
    if (eventCode === 308 && rawMsg.startsWith('{')) {
      try {
        const parsed = JSON.parse(rawMsg);
        if (parsed && typeof parsed.dev_model === 'string') {
          deviceModel = parsed.dev_model.trim().slice(0, 64);
        }
      } catch {
        // Ignore malformed CastMate device metadata JSON.
      }
    }
    if (deviceModel) {
      return { state: 'connected', protocol, eventCode, deviceModel };
    }
    return null;
  }
  if (code === 7 || code === 8) {
    // 12000001 (INIT_USB) & 12000002 (START_TWICE) are ignored in official 1.41.2 handleCastMateError.
    if (eventCode === 12000001 || eventCode === 12000002) {
      return null;
    }
    // Rapid unplug / service stop during USB handshake resets back to waiting.
    if (eventCode === 13030051 || eventCode === 13030052) {
      return { state: 'waiting', protocol, eventCode };
    }
    // qcast.dll ptl_timeout_handler (30018/30019 -> 13030018/13030019): 3s first-frame timer fired
    // while keeping qcast_connection2 alive (iPhone screen locked/static or awaiting unlock/replug).
    if (eventCode === 13030018 || eventCode === 13030019) {
      return {
        state: 'waiting_video',
        protocol,
        eventCode,
        reason: 'wake_phone',
        message: 'Unlock iPhone to start video',
      };
    }
    // User declined or has not yet tapped Trust on iPhone pairing prompt.
    if (eventCode === 13030004 || eventCode === 13030005 || eventCode === 13030053) {
      return {
        state: 'waiting_video',
        protocol,
        eventCode,
        reason: 'trust_phone',
        message: 'Tap Trust on iPhone',
      };
    }
    // Android USB handshake awaiting phone confirmation.
    if (eventCode === 12000022) {
      return {
        state: 'waiting_video',
        protocol,
        eventCode,
        reason: 'approve_phone',
        message: 'Approve screen cast on phone',
      };
    }
    // Missing or inaccessible WinUSB/libusb0 driver on Windows.
    if (eventCode === 12000013 || (eventCode >= 13030007 && eventCode <= 13030015)) {
      return {
        state: 'error',
        protocol,
        eventCode,
        reason: 'usb_driver',
        message: 'Install USB driver in Extension Hub, then reconnect phone.',
      };
    }
    return {
      state: 'error',
      protocol,
      eventCode,
      reason: 'cast_failed',
      message: 'Reconnect phone to retry.',
    };
  }
  return null;
}

// Strip Chromium's trailing USB "(vid:pid)" suffix, e.g. "HD Pro Webcam C920 (046d:082d)" -> "HD Pro Webcam C920".
function cleanChromiumCameraLabel(raw = '') {
  return String(raw || '')
    .replace(/\s*\([0-9a-f]{4}:[0-9a-f]{4}\)\s*$/i, '')
    .trim();
}

function extractCameraSlotSuffix(cleanName = '') {
  const m = String(cleanName || '').match(/(?:#|\()\s*(\d+)\s*\)?$/);
  return m ? Number(m[1]) : 1;
}

// Match a DirectShow camera device against Chromium navigator.mediaDevices.enumerateDevices()
// entries so WDM/AVStream FORMAT_VideoInfo2 virtual cameras (such as Iriun Webcam, which
// dshow_visual_source.dll VideoInputPin::CheckMediaType rejects with E_INVALIDARG) open cleanly
// through Chromium's Windows Media Foundation / DirectShow capture pipeline.
function matchChromiumVideoInputDevice(wantedDevice = {}, mediaDevices = []) {
  const list = Array.isArray(mediaDevices)
    ? mediaDevices.filter((d) => d && typeof d.deviceId === 'string' && d.deviceId.trim())
    : [];
  if (list.length === 0) return null;
  const sanitized = sanitizeCameraDevice(wantedDevice);
  const wantedRaw = sanitized.name;
  const wantedClean = cleanChromiumCameraLabel(wantedRaw);
  if (!wantedClean) {
    return list.length === 1 ? list[0] : null;
  }
  const wantedLow = wantedClean.toLowerCase();
  const wantedSlot = extractCameraSlotSuffix(wantedClean);

  const exactRaw = list.find((d) => String(d.label || '').trim() === wantedRaw);
  if (exactRaw) return exactRaw;

  const exactClean = list.find(
    (d) => cleanChromiumCameraLabel(d.label).toLowerCase() === wantedLow
  );
  if (exactClean) return exactClean;

  const partial = list.find((d) => {
    const dc = cleanChromiumCameraLabel(d.label);
    const dl = dc.toLowerCase();
    if (!dl) return false;
    if (extractCameraSlotSuffix(dc) !== wantedSlot) return false;
    return dl.includes(wantedLow) || wantedLow.includes(dl);
  });
  return partial || null;
}

function describeChromiumCameraError(errName = '', camName = '') {
  const n = String(errName || '').trim();
  const label = String(camName || '').trim() || 'Camera';
  if (n === 'NotReadableError' || n === 'TrackStartError') {
    return `${label} is busy in another app. Close other camera apps (OBS, browser, Discord) and try again.`;
  }
  if (n === 'NotAllowedError' || n === 'PermissionDeniedError' || n === 'SecurityError') {
    return 'Camera access is blocked by Windows. Enable Windows Settings > Privacy & security > Camera, then try again.';
  }
  if (n === 'NotFoundError' || n === 'DevicesNotFoundError' || n === 'OverconstrainedError') {
    return `${label} is not available. Open the camera app (e.g. Iriun / Camo) or reconnect the device, then click Refresh in Properties.`;
  }
  return `Could not open ${label}. Make sure the camera app is running and not locked by another program.`;
}

const CAMERA_RESIZE_PREFIX = '__TTL_CAM_RESIZE__:';

function buildCameraCaptureHtml(blurAmount = 0, colorKeySpec = null) {
  const blurPx = Math.max(0, Math.min(40, Number(blurAmount) || 0));
  // Achromatic color key: the camera renders through the WebGL keying
  // canvas on a transparent page (window is transparent too), so the
  // keyed background is real alpha in the capture texture. Background
  // blur wins when both are on: segmentation already removes the
  // background, and its composite canvas is opaque by design.
  const keySpec = blurPx > 0 || !colorKeySpec
    ? null
    : normalizeColorKeySpec({ kind: 'chroma_key', enabled: true, ...colorKeySpec });
  const pageBg = keySpec ? 'transparent' : '#000';
  return [
    '<!doctype html><html><head><meta charset="utf-8">',
    `<style>html,body{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:${pageBg}}video,canvas{width:100%;height:100%;object-fit:fill;display:block;background:${pageBg}}</style>`,
    `</head><body><video id="v" autoplay playsinline muted${keySpec ? ' style="display:none"' : ''}></video><canvas id="c" style="display:none"></canvas>${keySpec ? '<canvas id="k"></canvas>' : ''}<script>`,
    ...(keySpec
      ? [
          'window.__ttlKeySource = document.getElementById("v");',
          'window.__ttlKeyCanvas = document.getElementById("k");',
          `window.__ttlKeySpec = ${JSON.stringify({ ...keySpec, opaqueSource: true })};`,
          'window.__ttlKeyIsVideo = true;',
          colorKeyPageScript(),
        ]
      : []),
    '(() => {',
    '  let activeStream = null;',
    '  const video = document.getElementById("v");',
    '  window.__ttlStopCam = () => {',
    '    try { video.srcObject = null; if (activeStream) { activeStream.getTracks().forEach((t) => { try { t.stop(); } catch {} }); activeStream = null; } } catch {}',
    '  };',
    '  video.addEventListener("resize", () => {',
    '    if (video.videoWidth >= 16 && video.videoHeight >= 16) {',
    `      console.log(${JSON.stringify(CAMERA_RESIZE_PREFIX)} + video.videoWidth + "x" + video.videoHeight);`,
    '    }',
    '  });',
    '  window.__ttlEnumerateCams = async () => {',
    '    if (!navigator.mediaDevices || !navigator.mediaDevices.enumerateDevices) return [];',
    '    let list = (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === "videoinput");',
    '    if (list.length > 0 && list.every((d) => !d.label)) {',
    '      for (const cand of list) {',
    '        try {',
    '          const probe = await navigator.mediaDevices.getUserMedia({ audio: false, video: cand.deviceId ? { deviceId: { exact: cand.deviceId } } : true });',
    '          probe.getTracks().forEach((t) => { try { t.stop(); } catch {} });',
    '          list = (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === "videoinput");',
    '          if (list.some((d) => d.label)) break;',
    '        } catch {}',
    '      }',
    '    }',
    '    return list.map((d) => ({ deviceId: d.deviceId, label: d.label || "" }));',
    '  };',
    '  window.__ttlStartCam = async (deviceId, reqW, reqH, reqFps) => {',
    '    window.__ttlStopCam();',
    '    let stream = null;',
    '    try {',
    '      stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { deviceId: { exact: deviceId }, width: { ideal: reqW }, height: { ideal: reqH }, frameRate: { ideal: reqFps, max: Math.max(reqFps, 60) } } });',
    '    } catch (firstErr) {',
    '      try {',
    '        stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { deviceId: { exact: deviceId } } });',
    '      } catch (secondErr) {',
    '        const e = secondErr || firstErr || {};',
    '        return { ok: false, name: String(e.name || "Error"), message: String(e.message || e) };',
    '      }',
    '    }',
    '    activeStream = stream;',
    '    video.srcObject = stream;',
    '    try { await video.play(); } catch {}',
    '    const deadline = Date.now() + 5500;',
    '    while (Date.now() < deadline) {',
    '      if (video.videoWidth >= 16 && video.videoHeight >= 16) return { ok: true, width: video.videoWidth, height: video.videoHeight };',
    '      await new Promise((r) => setTimeout(r, 40));',
    '    }',
    '    const track = stream.getVideoTracks()[0];',
    '    const settings = (track && typeof track.getSettings === "function" && track.getSettings()) || {};',
    '    const sw = Number(settings.width) || 0;',
    '    const sh = Number(settings.height) || 0;',
    '    if (sw >= 16 && sh >= 16) return { ok: true, width: sw, height: sh };',
    '    window.__ttlStopCam();',
    '    return { ok: false, name: "NotReadableError", message: "Timed out waiting for first camera frame" };',
    '  };',
    '  // ---- Background blur: person segmentation composite ----',
    '  // Person stays sharp; only background blurred (MediaPipe Selfie',
    '  // Segmentation from CDN on first use). If the model cannot load',
    '  // (offline), plain sharp camera video shows instead of whole-frame blur.',
    '  //',
    '  // Perf (very light): this ONE canvas feeds both the editor preview',
    '  // and the LIVE output (native capture / paint PNG) - the page has no',
    '  // preview-vs-output signal, so the output canvas and the sharp',
    '  // person stay at full camera resolution and only the work around',
    '  // them is cut: segmentation input <=192px long edge at <=10 fps',
    '  // (adaptive 10/8/6 fps from measured inference+render time, one',
    '  // send in flight, frames dropped never queued, idle gap after slow',
    '  // inference); composite <=24 fps (adaptive 24/20/15); the blurred',
    '  // background is cached and refreshed at <=12 fps (adaptive',
    '  // 12/10/8) on a <=384px canvas instead of re-blurring every',
    '  // composite; a 32px probe skips segmentation+composite while the',
    '  // frame is static (heartbeat only), and a paused/ended/muted track',
    '  // parks the loop on a slow timer instead of spinning rAF.',
    '  // Tradeoff: mask edges are coarser (192px mask upscaled), the mask',
    '  // trails fast motion by up to ~100ms, and the background blur is',
    '  // softer/more pixelated than a full-res blur. Person pixels and',
    '  // output size are unchanged.',
    '  const BLUR_PX = __BLUR_PX__;',
    '  if (BLUR_PX > 0) {',
    '    const SEG_MAX_DIM = 192;',
    '    const BG_MAX_DIM = 384;',
    '    // [segFps, compositeFps, bgRefreshFps] per load level.',
    '    const LOAD_LEVELS = [[10, 24, 12], [8, 20, 10], [6, 15, 8]];',
    '    const canvas = document.getElementById("c");',
    '    const ctx = canvas.getContext("2d", { alpha: false, desynchronized: true });',
    '    const person = document.createElement("canvas");',
    '    const pctx = person.getContext("2d", { desynchronized: true });',
    '    const segInput = document.createElement("canvas");',
    '    const sctx = segInput.getContext("2d", { alpha: false });',
    '    const mask = document.createElement("canvas");',
    '    const mctx = mask.getContext("2d");',
    '    const bg = document.createElement("canvas");',
    '    const bctx = bg.getContext("2d", { alpha: false });',
    '    const probe = document.createElement("canvas");',
    '    probe.width = 32; probe.height = 18;',
    '    const probeCtx = probe.getContext("2d", { alpha: false, willReadFrequently: true });',
    '    let maskReady = false;',
    '    let shown = false;',
    '    let sending = false;',
    '    let stopped = false;',
    '    let segFailures = 0;',
    '    let nextSegAt = 0;',
    '    let lastRender = -Infinity;',
    '    let lastBgAt = -Infinity;',
    '    let sizedW = 0;',
    '    let sizedH = 0;',
    '    let loadLevel = 0;',
    '    let segDurEma = 0;',
    '    let renderDurEma = 0;',
    '    let fastStreak = 0;',
    '    let lastProbe = null;',
    '    let staticSince = 0;',
    '    let lastStaticBeat = -Infinity;',
    '    const loadScript = (src) => new Promise((resolve, reject) => {',
    '      const s = document.createElement("script");',
    '      s.src = src; s.onload = resolve; s.onerror = reject;',
    '      document.head.appendChild(s);',
    '    });',
    '    const giveUp = (e) => {',
    '      if (stopped) return;',
    '      stopped = true;',
    '      canvas.style.display = "none";',
    '      video.style.display = "block";',
    '      console.log("background blur unavailable: " + ((e && e.message) || e));',
    '    };',
    '    const ensureSizes = () => {',
    '      const w = video.videoWidth, h = video.videoHeight;',
    '      if (w < 16 || h < 16) return false;',
    '      if (w === sizedW && h === sizedH) return true;',
    '      sizedW = w; sizedH = h;',
    '      canvas.width = w; canvas.height = h;',
    '      ctx.imageSmoothingEnabled = true;',
    '      ctx.imageSmoothingQuality = "low";',
    '      person.width = w; person.height = h;',
    '      pctx.imageSmoothingEnabled = true;',
    '      pctx.imageSmoothingQuality = "low";',
    '      const segScale = Math.min(1, SEG_MAX_DIM / Math.max(w, h));',
    '      const sw = Math.max(16, Math.round(w * segScale));',
    '      const sh = Math.max(16, Math.round(h * segScale));',
    '      if (segInput.width !== sw || segInput.height !== sh) {',
    '        segInput.width = sw; segInput.height = sh;',
    '      }',
    '      if (mask.width !== sw || mask.height !== sh) {',
    '        mask.width = sw; mask.height = sh;',
    '        maskReady = false;',
    '      }',
    '      const bgScale = Math.min(0.34, Math.max(0.12, 4 / BLUR_PX), BG_MAX_DIM / Math.max(w, h));',
    '      bg.width = Math.max(16, Math.round(w * bgScale));',
    '      bg.height = Math.max(16, Math.round(h * bgScale));',
    '      bctx.imageSmoothingEnabled = true;',
    '      bctx.imageSmoothingQuality = "low";',
    '      lastBgAt = -Infinity;',
    '      lastProbe = null;',
    '      staticSince = 0;',
    '      return true;',
    '    };',
    '    const trackLive = () => {',
    '      if (video.paused || video.ended || video.readyState < 2) return false;',
    '      const stream = video.srcObject;',
    '      const track = stream && stream.getVideoTracks ? stream.getVideoTracks()[0] : null;',
    '      return !track || (track.readyState === "live" && !track.muted);',
    '    };',
    '    // Cheap static-frame probe: mean abs diff on a 32x18 thumbnail,',
    '    // sampled every 4th pixel. Returns true only after the picture',
    '    // has been still for a while, so brief pauses keep full rate.',
    '    const frameStatic = (now) => {',
    '      try {',
    '        probeCtx.drawImage(video, 0, 0, 32, 18);',
    '        const data = probeCtx.getImageData(0, 0, 32, 18).data;',
    '        let diff = 0, n = 0;',
    '        if (lastProbe) {',
    '          for (let i = 0; i < data.length; i += 16) {',
    '            diff += Math.abs(data[i] - lastProbe[i]); n += 1;',
    '          }',
    '        }',
    '        lastProbe = data;',
    '        if (n && diff / n > 1.5) { staticSince = 0; return false; }',
    '        if (!staticSince) staticSince = now;',
    '        return now - staticSince > 600;',
    '      } catch { return false; }',
    '    };',
    '    const adaptLoad = () => {',
    '      const heavy = segDurEma > 100 || renderDurEma > 20;',
    '      const busy = segDurEma > 60 || renderDurEma > 12;',
    '      if (heavy && loadLevel < 2) { loadLevel = 2; fastStreak = 0; }',
    '      else if (busy && loadLevel < 1) { loadLevel = 1; fastStreak = 0; }',
    '      else if (!busy && loadLevel > 0) {',
    '        fastStreak += 1;',
    '        if (fastStreak >= 30) { loadLevel -= 1; fastStreak = 0; }',
    '      } else fastStreak = 0;',
    '    };',
    '    const render = (now) => {',
    '      const w = sizedW, h = sizedH;',
    '      if (!w || !h || !maskReady) return;',
    '      const started = performance.now();',
    '      const bgInterval = 1000 / LOAD_LEVELS[loadLevel][2];',
    '      if (now - lastBgAt >= bgInterval) {',
    '        lastBgAt = now;',
    '        const bw = bg.width, bh = bg.height;',
    '        const blur = Math.max(1, BLUR_PX * bw / w);',
    '        const m = blur * 2;',
    '        bctx.save();',
    '        bctx.filter = "blur(" + blur + "px)";',
    '        bctx.drawImage(video, -m, -m, bw + m * 2, bh + m * 2);',
    '        bctx.restore();',
    '      }',
    '      ctx.drawImage(bg, 0, 0, w, h);',
    '      pctx.save();',
    '      pctx.clearRect(0, 0, w, h);',
    '      pctx.drawImage(mask, 0, 0, w, h);',
    '      pctx.globalCompositeOperation = "source-in";',
    '      pctx.drawImage(video, 0, 0, w, h);',
    '      pctx.restore();',
    '      ctx.drawImage(person, 0, 0);',
    '      if (!shown) {',
    '        shown = true;',
    '        canvas.style.display = "block";',
    '        video.style.display = "none";',
    '      }',
    '      const dur = performance.now() - started;',
    '      renderDurEma = renderDurEma ? renderDurEma * 0.8 + dur * 0.2 : dur;',
    '    };',
    '    (async () => {',
    '      try {',
    '        await loadScript("https://cdn.jsdelivr.net/npm/@mediapipe/selfie_segmentation@0.1/selfie_segmentation.js");',
    '        const seg = new SelfieSegmentation({ locateFile: (f) => "https://cdn.jsdelivr.net/npm/@mediapipe/selfie_segmentation@0.1/" + f });',
    '        // modelSelection 1 = landscape (256x144) model, the lighter of',
    '        // the two in this package; 0 (general, 256x256) costs ~1.8x the',
    '        // pixels per inference for slightly cleaner edges.',
    '        seg.setOptions({ modelSelection: 1 });',
    '        seg.onResults((res) => {',
    '          if (stopped || !res || !res.segmentationMask) return;',
    '          mctx.save();',
    '          mctx.clearRect(0, 0, mask.width, mask.height);',
    '          mctx.drawImage(res.segmentationMask, 0, 0, mask.width, mask.height);',
    '          mctx.restore();',
    '          maskReady = true;',
    '          segFailures = 0;',
    '        });',
    '        const tick = (now) => {',
    '          if (stopped) return;',
    '          // Parked camera (paused/ended/muted track): poll slowly for',
    '          // it to come back instead of spinning rAF + segmentation.',
    '          // document.hidden is NOT used: this window is hidden by',
    '          // design while its capture feeds preview and LIVE.',
    '          if (!trackLive()) { setTimeout(() => requestAnimationFrame(tick), 250); return; }',
    '          requestAnimationFrame(tick);',
    '          if (!ensureSizes()) return;',
    '          const segInterval = 1000 / LOAD_LEVELS[loadLevel][0];',
    '          const renderInterval = 1000 / LOAD_LEVELS[loadLevel][1];',
    '          const segDue = !sending && now >= nextSegAt;',
    '          // Probe only when segmentation is due (<=10/s), never per rAF.',
    '          const still = segDue && maskReady && frameStatic(now);',
    '          if (still && now - lastStaticBeat < 1000) {',
    '            // Re-probe at 4/s while still, never per rAF.',
    '            nextSegAt = now + 250;',
    '            return;',
    '          }',
    '          if (still) lastStaticBeat = now;',
    '          if (maskReady && now - lastRender >= renderInterval) {',
    '            lastRender = now;',
    '            render(now);',
    '          }',
    '          if (segDue) {',
    '            sending = true;',
    '            const segStart = now;',
    '            sctx.drawImage(video, 0, 0, segInput.width, segInput.height);',
    '            const started = performance.now();',
    '            seg.send({ image: segInput }).then(() => {',
    '              const dur = performance.now() - started;',
    '              segDurEma = segDurEma ? segDurEma * 0.7 + dur * 0.3 : dur;',
    '              adaptLoad();',
    '              // Idle gap after slow inference keeps its CPU duty cycle',
    '              // near 60% instead of back-to-back saturation.',
    '              nextSegAt = Math.max(segStart + segInterval, performance.now() + Math.min(120, dur * 0.6));',
    '            }).catch((e) => {',
    '              segFailures += 1;',
    '              nextSegAt = performance.now() + 250 * Math.min(8, segFailures);',
    '              if (segFailures >= 5) giveUp(e);',
    '            }).then(() => { sending = false; });',
    '          }',
    '        };',
    '        requestAnimationFrame(tick);',
    '      } catch (e) {',
    '        giveUp(e);',
    '      }',
    '    })();',
    '  }',
    '})();',
    '</script></body></html>',
  ].join('\n').replace('__BLUR_PX__', String(blurPx));
}

module.exports = {
  shouldCaptureGameViaWindowWgc,
  computeWindowClientCrop,
  selectWindowClientCropForCapturedSize,
  normalizeClientCropFromVisualAttr,
  resolveVisualClientCropState,
  buildClientAreaWindowCreateParams,
  resolveMonitorParamForLayer,
  resolveLayerWithLiveSourceSize,
  shouldResyncDynamicVisual,
  composeLayerTransformWithClientCrop,
  resolveLiveWindowParam,
  analyzeBitmapPixels,
  VISUAL_FILTER_TYPE,
  buildVisualFilterPayload,
  sanitizeCameraDevice,
  resolveLiveCameraDevice,
  cameraPresetForSize,
  describeCameraCreateFailure,
  buildCameraCreateParam,
  cleanChromiumCameraLabel,
  matchChromiumVideoInputDevice,
  describeChromiumCameraError,
  CAMERA_RESIZE_PREFIX,
  buildCameraCaptureHtml,
  layerBackgroundBlurAmount,
  normalizeColorKeySpec,
  layerColorKeySpec,
  normalizeChromaKeySpec,
  layerChromaKeySpec,
  matchDesktopCaptureSource,
  buildCaptureKeyHtml,
  computeCaptureKeySize,
  computeConnectedKeyMask,
  colorKeyCoverage,
  applyColorKeyToBgra,
  buildColorKeyMediaHtml,
  shouldRestartMediaOnActive,
  buildFavCreateParam,
  isAnimatedTextLayer,
  isGifMediaLayer,
  buildCanvasTransitionFilterPayload,
  layoutCanvasId,
  shouldUseMediaSdkSceneTransition,
  shouldPreserveOutgoingCanvas,
  orderVisualIdsTopToBottom,
  parseCastMateEventPayload,
};
