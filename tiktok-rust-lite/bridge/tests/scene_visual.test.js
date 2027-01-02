'use strict';

// Geometry regression tests for the MediaSDK transform composition.
// Run: node --test bridge/tests/scene_visual.test.js
const test = require('node:test');
const assert = require('node:assert/strict');
const {
  composeLayerTransformWithClientCrop,
  resolveLayerWithLiveSourceSize,
  buildFavCreateParam,
  resolveVisualClientCropState,
  isGifMediaLayer,
  normalizeColorKeySpec,
  layerColorKeySpec,
  colorKeyCoverage,
  applyColorKeyToBgra,
  buildVisualFilterPayload,
  buildColorKeyMediaHtml,
  buildCameraCaptureHtml,
  layerChromaKeySpec,
  matchDesktopCaptureSource,
  buildCaptureKeyHtml,
  computeConnectedKeyMask,
  computeCaptureKeySize,
} = require('../app/protocol/scene_visual.js');
const { browserCaptureRoute } = require('../app/runtime/browser_source.js');
// ipc_browser needs protobufjs (installed in the staged bridge runtime,
// not in a bare checkout); the signature test skips without it.
let buildSceneLayerSignature = null;
try {
  ({ buildSceneLayerSignature } = require('../app/protocol/ipc_browser.js'));
} catch { /* protobufjs unavailable */ }

// Painted rect MediaSDK produces from a uniAttr: the clip pre-crops and
// re-origins the texture, so the painted top-left is `translate` and
// the painted size is (size - clip) * scale.
function paintedRect(attr) {
  const clip = attr.transform.clip;
  const prep = attr.prepareClip;
  const clipL = clip.x + prep.x * attr.size.x;
  const clipR = clip.z + prep.z * attr.size.x;
  const clipT = clip.y + prep.y * attr.size.y;
  const clipB = clip.w + prep.w * attr.size.y;
  return {
    x: attr.transform.translate.x,
    y: attr.transform.translate.y,
    w: (attr.size.x - clipL - clipR) * attr.transform.scale.x,
    h: (attr.size.y - clipT - clipB) * attr.transform.scale.y,
  };
}

test('run #17 window capture: cropped content fills the resize box exactly', () => {
  // Screenshot geometry: box X588 Y-23 W1016 H1080, symmetric Fill crop.
  const layer = {
    kind: 'window', x: 588, y: -23, width: 1016, height: 1080,
    sourceWidth: 1758, sourceHeight: 1080,
    cropLeft: 371, cropRight: 371, cropTop: 0, cropBottom: 0,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, null);
  assert.deepEqual(paintedRect(attr), { x: 588, y: -23, w: 1016, h: 1080 });
  assert.equal(attr.transform.clip.x, 371);
  assert.equal(attr.transform.clip.z, 371);
});

test('alt+drag crop right cuts content at the new box edge', () => {
  const layer = {
    kind: 'window', x: 588, y: -23, width: 887, height: 1080,
    sourceWidth: 1758, sourceHeight: 1080,
    cropLeft: 371, cropRight: 500, cropTop: 0, cropBottom: 0,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, null);
  assert.deepEqual(paintedRect(attr), { x: 588, y: -23, w: 887, h: 1080 });
});

test('crop on all four sides stays inside the box', () => {
  const layer = {
    kind: 'monitor', x: 100, y: 50, width: 800, height: 450,
    sourceWidth: 1920, sourceHeight: 1080,
    cropLeft: 160, cropRight: 160, cropTop: 90, cropBottom: 90,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 3, null);
  assert.deepEqual(paintedRect(attr), { x: 100, y: 50, w: 800, h: 450 });
});

test('window client insets plus user crop fill the box', () => {
  const clientCrop = {
    valid: true, frameWidth: 1920, frameHeight: 1080,
    clientWidth: 1904, clientHeight: 1009,
    insetLeft: 8, insetTop: 63, insetRight: 8, insetBottom: 8,
  };
  const layer = {
    kind: 'window', x: 0, y: 0, width: 952, height: 1009,
    sourceWidth: 1904, sourceHeight: 1009,
    cropLeft: 476, cropRight: 476, cropTop: 0, cropBottom: 0,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, clientCrop);
  assert.deepEqual(paintedRect(attr), { x: 0, y: 0, w: 952, h: 1009 });
  assert.equal(attr.transform.clip.x, 8 + 476);
  assert.equal(attr.transform.clip.y, 63);
});

test('zoom-follow prepareClip fills the box and tracks inside it', () => {
  const layer = {
    kind: 'monitor', x: 0, y: 0, width: 1920, height: 1080,
    sourceWidth: 1920, sourceHeight: 1080,
    cropLeft: 480, cropRight: 480, cropTop: 270, cropBottom: 270,
    zoomFollow: true,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 3, null);
  assert.deepEqual(paintedRect(attr), { x: 0, y: 0, w: 1920, h: 1080 });
  assert.equal(attr.prepareClip.x, 0.25);
  assert.deepEqual(attr.transform.clip, { x: 0, y: 0, z: 0, w: 0 });
});

test('box narrower than 4px is not floored outside the resize line', () => {
  const layer = {
    kind: 'image', x: 10, y: 10, width: 2, height: 3,
    sourceWidth: 100, sourceHeight: 100,
    cropLeft: 0, cropRight: 0, cropTop: 0, cropBottom: 0,
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 5, null);
  assert.deepEqual(paintedRect(attr), { x: 10, y: 10, w: 2, h: 3 });
});

test('parent clip cuts the child at the parent resize line', () => {
  const layer = {
    kind: 'window', x: 100, y: 100, width: 800, height: 450,
    sourceWidth: 1600, sourceHeight: 900,
    cropLeft: 0, cropRight: 0, cropTop: 0, cropBottom: 0,
    parentClip: [300, 100, 700, 550],
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, null);
  // Scale is 0.5, so a 200px canvas cut is a 400px source cut; the
  // painted rect is exactly box ∩ parent.
  assert.deepEqual(paintedRect(attr), { x: 300, y: 100, w: 400, h: 450 });
  assert.equal(attr.transform.clip.x, 400);
  assert.equal(attr.transform.clip.z, 400);
  assert.equal(attr.visible, true);
});

test('parent clip under flip cuts the mirrored source edge', () => {
  const layer = {
    kind: 'window', x: 100, y: 100, width: 800, height: 450,
    sourceWidth: 1600, sourceHeight: 900,
    cropLeft: 0, cropRight: 0, cropTop: 0, cropBottom: 0,
    flipH: true,
    parentClip: [300, 100, 900, 550],
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, null);
  assert.deepEqual(paintedRect(attr), { x: 300, y: 100, w: 600, h: 450 });
  // Canvas-left cut removes the source-right edge when flipped.
  assert.equal(attr.transform.clip.x, 0);
  assert.equal(attr.transform.clip.z, 400);
});

test('child clipped away by parent is invisible on the live canvas', () => {
  const layer = {
    kind: 'window', x: 100, y: 100, width: 200, height: 200,
    sourceWidth: 400, sourceHeight: 400,
    cropLeft: 0, cropRight: 0, cropTop: 0, cropBottom: 0,
    parentClip: [500, 500, 900, 900],
  };
  const attr = composeLayerTransformWithClientCrop(layer, 1920, 1080, 60, 1, null);
  assert.equal(attr.visible, false);
});

test('ordinary crop rescales when the live texture size differs', () => {
  const layer = {
    kind: 'monitor', x: 0, y: 0, width: 960, height: 1080,
    sourceWidth: 1536, sourceHeight: 864,
    cropLeft: 384, cropRight: 384, cropTop: 0, cropBottom: 0,
  };
  const resolved = resolveLayerWithLiveSourceSize(layer, {
    backend: 'ls_monitor', kind: 'monitor', sourceWidth: 1920, sourceHeight: 1080,
  });
  assert.equal(resolved.sourceWidth, 1920);
  assert.equal(resolved.cropLeft, 480);
  assert.equal(resolved.cropRight, 480);
  const attr = composeLayerTransformWithClientCrop(resolved, 1920, 1080, 60, 3, null);
  assert.deepEqual(paintedRect(attr), { x: 0, y: 0, w: 960, h: 1080 });
});

test('gif media forces software decode and mute, keeps loop setting', () => {
  const layer = { mediaPath: 'C:\\media\\dance.GIF', mediaLoop: false, mediaHardDecode: true, mediaMuted: false, mediaVolume: 1 };
  assert.equal(isGifMediaLayer(layer), true);
  const param = buildFavCreateParam(layer);
  assert.equal(param.enableHardDecode, false);
  assert.equal(param.audioSetting.mute, true);
  assert.equal(param.audioSetting.volume, 0);
  assert.equal(param.materialParam.loop, false);
  assert.equal(isGifMediaLayer({ mediaPath: 'C:\\media\\clip.mp4' }), false);
});

test('scene switch recreating a cropped window does not double-crop', () => {
  // Regression: the visual is recreated on scene switch with a uniAttr
  // already carrying the user crop (398x594 box, crop 200/200). The
  // echoed GetVisualUniAttr clip must not be re-parsed as window
  // insets; only the real Win32 insets (8/63/8/8) are client crop.
  const visualAttr = {
    size: { x: 814, y: 657 },
    transform: { size: { x: 814, y: 657 }, clip: { x: 208, y: 63, z: 208, w: 8 } },
    prepareClip: { x: 0, y: 0, z: 0, w: 0 },
  };
  const win32Crop = {
    valid: true, frameWidth: 814, frameHeight: 657,
    clientWidth: 798, clientHeight: 586,
    insetLeft: 8, insetTop: 63, insetRight: 8, insetBottom: 8,
  };
  const resolved = resolveVisualClientCropState({
    backend: 'ls_window',
    customUniAttrApplied: true,
    isVisualReady: true,
    visualAttr,
    windowSize: { x: 814, y: 657 },
    hwnd: '1234',
    win32Crop,
    win32Queried: true,
    fallbackSourceWidth: 798,
    fallbackSourceHeight: 586,
  });
  assert.deepEqual(resolved.clientCrop, win32Crop);
  assert.equal(resolved.sourceWidth, 798);
  assert.equal(resolved.sourceHeight, 586);
  // Content shrinks into the resized box exactly once.
  const layer = {
    kind: 'window', x: 10, y: 20, width: 398, height: 586,
    sourceWidth: 798, sourceHeight: 586,
    cropLeft: 200, cropRight: 200, cropTop: 0, cropBottom: 0,
  };
  const attr = composeLayerTransformWithClientCrop(
    layer, 1280, 720, 60, 1, resolved.clientCrop
  );
  assert.deepEqual(paintedRect(attr), { x: 10, y: 20, w: 398, h: 586 });
  assert.equal(attr.transform.clip.x, 208);
  assert.equal(attr.transform.clip.z, 208);
});

// ---- Achromatic color key (black/white/gray background) ----

function keyFilter(color, keyColorRgb, extra = {}) {
  return {
    id: 'f1', kind: 'chroma_key', enabled: true,
    color, colorKey: true, keyColorRgb,
    similarity: 35, smoothness: 8, spill: 10, opacity: 100,
    ...extra,
  };
}

// 2x1 BGRA: [background, subject]
function bgraPair(bg, subject) {
  return Buffer.from([
    bg[2], bg[1], bg[0], 255,
    subject[2], subject[1], subject[0], 255,
  ]);
}

test('black background keys out, white/gray subject stays', () => {
  const spec = normalizeColorKeySpec(keyFilter(0x000000, [0, 0, 0]));
  assert.ok(spec);
  // Near-black compression noise keys too.
  assert.equal(colorKeyCoverage(8, 8, 8, spec), 0);
  // White and mid-gray subject parts are NOT erased (the chroma-space bug).
  assert.equal(colorKeyCoverage(255, 255, 255, spec), 1);
  assert.equal(colorKeyCoverage(128, 128, 128, spec), 1);
  const buf = bgraPair([0, 0, 0], [240, 240, 240]);
  assert.equal(applyColorKeyToBgra(buf, 2, 1, spec), 1);
  assert.equal(buf[3], 0);
  assert.deepEqual([...buf.subarray(4, 8)], [240, 240, 240, 255]);
});

test('white background keys out, black/gray subject stays', () => {
  const spec = normalizeColorKeySpec(keyFilter(0xffffff, [255, 255, 255]));
  assert.ok(spec);
  assert.equal(colorKeyCoverage(248, 248, 248, spec), 0);
  assert.equal(colorKeyCoverage(0, 0, 0, spec), 1);
  assert.equal(colorKeyCoverage(90, 90, 90, spec), 1);
  const buf = bgraPair([255, 255, 255], [20, 20, 20]);
  assert.equal(applyColorKeyToBgra(buf, 2, 1, spec), 1);
  assert.equal(buf[3], 0);
  assert.deepEqual([...buf.subarray(4, 8)], [20, 20, 20, 255]);
});

test('gray key and soft edge from similarity/smoothness', () => {
  const spec = normalizeColorKeySpec(keyFilter(0x808080, [128, 128, 128], {
    similarity: 10, smoothness: 20,
  }));
  assert.equal(colorKeyCoverage(128, 128, 128, spec), 0);
  const mid = colorKeyCoverage(150, 150, 150, spec);
  assert.ok(mid > 0 && mid < 1, `soft edge coverage ${mid}`);
  assert.equal(colorKeyCoverage(255, 0, 0, spec), 1);
});

test('green screen stays on MediaSDK chroma, achromatic never sent there', () => {
  const green = buildVisualFilterPayload({
    id: 'f', kind: 'chroma_key', enabled: true, color: 0x00ff00,
    colorKey: false, keyColorRgb: [0, 255, 0],
    similarity: 35, smoothness: 8, spill: 10, opacity: 100,
  });
  assert.equal(green.filterType, 5);
  assert.equal(green.visualFilter.chromaKeyFilter.color, 0x00ff00);
  assert.equal(buildVisualFilterPayload(keyFilter(0x000000, [0, 0, 0])), null);
  assert.equal(buildVisualFilterPayload(keyFilter(0xffffff, [255, 255, 255])), null);
  // Saturated key is not a color key even if flagged.
  assert.equal(normalizeColorKeySpec(keyFilter(0x00ff00, [0, 255, 0])), null);
  // Disabled filter does not route.
  assert.equal(layerColorKeySpec({ filters: [keyFilter(0, [0, 0, 0], { enabled: false })] }), null);
});

test('layer signature signs color-key presence, not slider values', { skip: !buildSceneLayerSignature }, () => {
  const base = { kind: 'media', mediaPath: 'C:\\v\\fire.mp4', sourceWidth: 720, sourceHeight: 1280 };
  const off = buildSceneLayerSignature({ ...base, filters: [] });
  const on = buildSceneLayerSignature({ ...base, filters: [keyFilter(0, [0, 0, 0])] });
  const slider = buildSceneLayerSignature({
    ...base, filters: [keyFilter(0, [0, 0, 0], { similarity: 60, smoothness: 20 })],
  });
  assert.notEqual(on, off);
  assert.equal(slider, on);
});

test('color-key pages carry the RGB-distance shader and spec', () => {
  const spec = normalizeColorKeySpec(keyFilter(0x000000, [0, 0, 0]));
  const html = buildColorKeyMediaHtml(spec, { mediaUrl: '/key-media/x', isVideo: true, loop: true });
  assert.match(html, /length\(c\.rgb - uKeyColor\) \* 1\.4/);
  assert.match(html, /background:transparent/);
  assert.match(html, /__ttlSetColorKey/);
  const cam = buildCameraCaptureHtml(0, spec);
  assert.match(cam, /id="k"/);
  assert.match(cam, /background:transparent/);
  // Blur wins over keying; no key canvas then.
  assert.doesNotMatch(buildCameraCaptureHtml(18, spec), /id="k"/);
});

test('native capture chroma: any color spec, source match, capture page', () => {
  for (const rgb of [[0,255,0],[255,255,255],[128,128,128],[0,0,255],[200,30,90]]) {
    const spec = layerChromaKeySpec({ filters: [keyFilter(0, rgb)] });
    assert.deepEqual(spec.keyColorRgb, rgb);
    assert.equal(colorKeyCoverage(rgb[0], rgb[1], rgb[2], spec), 0);
  }
  assert.equal(layerChromaKeySpec({ filters: [keyFilter(0,[0,255,0],{enabled:false})] }), null);
  const sources = [
    { id: 'screen:0:0', name: 'Entire screen', display_id: '111' },
    { id: 'window:0x1a2b:0', name: 'Avatar' },
    { id: 'screen:1:0', name: 'Screen 2', display_id: '222' },
  ];
  assert.equal(matchDesktopCaptureSource(sources, { hwnd: 0x1a2b }).name, 'Avatar');
  // Real Electron ids on Windows carry the HWND decimal: window:<hwnd>:0.
  const decimalSources = [
    { id: 'window:6699:0', name: 'Muse' },
    { id: 'window:1234:0', name: 'TikTok Rust Lite' },
  ];
  assert.equal(matchDesktopCaptureSource(decimalSources, { hwnd: 6699 }).name, 'Muse');
  assert.equal(matchDesktopCaptureSource(decimalSources, { hwnd: '6699' }).name, 'Muse');
  assert.equal(matchDesktopCaptureSource(decimalSources, { title: 'Muse — panggilan' }).name, 'Muse');
  assert.equal(matchDesktopCaptureSource(decimalSources, { hwnd: 9999, title: 'tidak ada' }), null);
  assert.equal(matchDesktopCaptureSource(sources, { title: 'avatar' }).id, 'window:0x1a2b:0');
  assert.equal(matchDesktopCaptureSource(sources, { screen: true, displayId: '222' }).id, 'screen:1:0');
  assert.equal(matchDesktopCaptureSource(sources, { screen: true, index: 1 }).id, 'screen:1:0');
  const html = buildCaptureKeyHtml(layerChromaKeySpec({filters:[keyFilter(0,[0,255,0])]}), 'window:0x1a2b:0', 1280, 720, 30);
  assert.match(html, /chromeMediaSource:"desktop"/);
  assert.match(html, /window:0x1a2b:0/);
  assert.match(html, /background:transparent/);
});

test('capture-key page takes native texture route, regular keyed page stays paint', () => {
  const spec = { keyColorRgb: [0, 255, 0] };
  // Window/game/monitor chroma: page keys itself in WebGL, so native
  // ls_browser texture (no per-frame PNG source swap = no Program
  // flicker, no serialize-queue flood delaying Transition sync).
  assert.equal(browserCaptureRoute({ colorKeySpec: spec, captureKey: true, nativeAvailable: true }), 'native');
  // Regular browser page does not key itself: bridge keys the bitmap.
  assert.equal(browserCaptureRoute({ colorKeySpec: spec, captureKey: false, nativeAvailable: true }), 'paint');
  assert.equal(browserCaptureRoute({ colorKeySpec: null, captureKey: false, nativeAvailable: true }), 'native');
  assert.equal(browserCaptureRoute({ colorKeySpec: spec, captureKey: true, nativeAvailable: false }), 'paint');
  const html = buildCaptureKeyHtml(layerChromaKeySpec({filters:[keyFilter(0,[0,255,0])]}), 'window:0x1a2b:0', 1280, 720, 30);
  assert.match(html, /preserveDrawingBuffer: false/);
});

test('chroma window match never falls back to whole screen; own window selectable', () => {
  const sources = [
    { id: 'screen:0:0', name: 'Entire screen', display_id: '111' },
    { id: 'window:0x1a2b:0', name: 'Avatar' },
    { id: 'window:0x99:0', name: 'TikTok Rust Lite' },
  ];
  // Stale HWND + layer-name title must not capture the desktop.
  assert.equal(matchDesktopCaptureSource(sources, { hwnd: 0xdead, title: 'Window Capture 3 2' }), null);
  assert.equal(matchDesktopCaptureSource(sources, { hwnd: '153' }).name, 'TikTok Rust Lite');
  assert.equal(matchDesktopCaptureSource(sources, { titleName: 'TikTok Rust Lite' }).id, 'window:0x99:0');
  assert.equal(matchDesktopCaptureSource(sources, { screen: true, index: 5 }), null);
  const html = buildCaptureKeyHtml(layerChromaKeySpec({filters:[keyFilter(0,[0,0,0])]}), 'window:0x1a2b:0', 720, 1280, 30);
  assert.match(html, /updateMask/);
  assert.match(html, /uUseMask/);
});

test('connected key mask: any color, subject interior survives, leak guarded', () => {
  // 10x10 frame: key-color background, subject block center whose interior
  // is also key-colored (black hair / green shirt) surrounded by skin tone.
  const frame = (bg, ring, core) => {
    const d = new Uint8ClampedArray(10 * 10 * 4);
    for (let y = 0; y < 10; y++) for (let x = 0; x < 10; x++) {
      const c = (x >= 3 && x <= 6 && y >= 3 && y <= 6)
        ? ((x === 4 || x === 5) && (y === 4 || y === 5) ? core : ring) : bg;
      const i = (y * 10 + x) * 4;
      d[i] = c[0]; d[i + 1] = c[1]; d[i + 2] = c[2]; d[i + 3] = 255;
    }
    return d;
  };
  for (const [bg, core] of [[[0,0,0],[0,0,0]], [[255,255,255],[255,255,255]],
      [[0,255,0],[0,255,0]], [[0,0,255],[0,0,255]]]) {
    const spec = { keyColorRgb: bg, similarity: 5, smoothness: 2 };
    const r = computeConnectedKeyMask(frame(bg, [220, 180, 150], core), 10, 10, spec);
    assert.equal(r.usable, true, `bg ${bg}`);
    assert.equal(r.mask[0], 1);            // border background removed
    assert.equal(r.mask[4 * 10 + 4], 0);   // key-colored interior kept
    assert.equal(r.mask[3 * 10 + 3], 0);   // subject ring kept
    assert.ok(r.coverage < 0.92);
  }
  // All key-colored frame (leaked flood / black readback): never blank all.
  const allBlack = new Uint8ClampedArray(10 * 10 * 4);
  for (let i = 0; i < 100; i++) allBlack[i * 4 + 3] = 255;
  const leak = computeConnectedKeyMask(allBlack, 10, 10,
    { keyColorRgb: [0, 0, 0], similarity: 5, smoothness: 2 });
  assert.equal(leak.usable, false);
  assert.equal(leak.reason, 'leak');
  // Alpha-0 readback (desktop capture premultiply loss): mask refused so
  // the shader distance key on the unpremultiplied texture takes over.
  const alphaZero = frame([0, 0, 0], [220, 180, 150], [0, 0, 0]);
  for (let i = 0; i < 100; i++) { alphaZero[i*4] = 0; alphaZero[i*4+1] = 0; alphaZero[i*4+2] = 0; alphaZero[i*4+3] = 0; }
  const az = computeConnectedKeyMask(alphaZero, 10, 10,
    { keyColorRgb: [0, 0, 0], similarity: 5, smoothness: 2 });
  assert.equal(az.usable, false);
  assert.equal(az.reason, 'alpha');
  // No key color at border: mask not usable, global distance key applies.
  const none = computeConnectedKeyMask(frame([220,180,150],[220,180,150],[220,180,150]), 10, 10,
    { keyColorRgb: [0, 255, 0], similarity: 5, smoothness: 2 });
  assert.equal(none.usable, false);
});

test('capture key page: opaque source, spill, mask guard; stale hwnd no fuzzy', () => {
  const html = buildCaptureKeyHtml(
    layerChromaKeySpec({ filters: [keyFilter(0, [0, 0, 0], { similarity: 5, smoothness: 2, spill: 0 })] }),
    'window:6699:0', 721, 1578, 30);
  assert.match(html, /"opaqueSource":true/);
  assert.match(html, /uOpaqueSource/);
  assert.match(html, /uSpill/);
  assert.match(html, /uGamma/);
  assert.match(html, /computeConnectedKeyMask/);
  assert.match(html, /result\.usable/);
  assert.match(html, /UNPACK_PREMULTIPLY_ALPHA_WEBGL, false/);
  // Stale HWND + containment-only title must not capture a different window.
  const sources = [
    { id: 'window:111:0', name: 'Muse — panggilan' },
    { id: 'window:222:0', name: 'Muse' },
  ];
  assert.equal(matchDesktopCaptureSource(sources, { hwnd: 9999, title: 'panggilan' }), null);
  // Exact title still re-binds; no-HWND fuzzy drift still works.
  assert.equal(matchDesktopCaptureSource(sources, { hwnd: 9999, title: 'Muse' }).id, 'window:222:0');
  assert.equal(matchDesktopCaptureSource(sources, { title: 'panggilan' }).id, 'window:111:0');
  // Defaults start low so a fresh filter cannot eat the subject.
  const fresh = layerChromaKeySpec({ filters: [{ kind: 'chroma_key', enabled: true, keyColorRgb: [0, 255, 0] }] });
  assert.equal(fresh.similarity, 14);
  assert.equal(fresh.smoothness, 5);
});

test('capture key size caps to display size, never upscales', () => {
  assert.deepEqual(computeCaptureKeySize(1366, 768, 720, 405), { width: 900, height: 506 });
  assert.deepEqual(computeCaptureKeySize(640, 480, 720, 540), { width: 640, height: 480 });
  assert.deepEqual(computeCaptureKeySize(1280, 720, 0, 0), { width: 1280, height: 720 });
});
