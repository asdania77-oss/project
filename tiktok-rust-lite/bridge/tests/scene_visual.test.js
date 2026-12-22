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
} = require('../app/protocol/scene_visual.js');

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
