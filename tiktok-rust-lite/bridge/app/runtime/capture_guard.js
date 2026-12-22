'use strict';

const { attachVisuals, missingVisuals } = require('./visual_sources.js');

// A local preview, an RTMP connection and a transparent overlay can all be healthy
// while the capture used by the encoder has no texture.
function hasSentVideo(stat) {
  return Number(stat?.totalVideoPackets) > 0 || Number(stat?.videoSendBitrate) > 0;
}

function createCaptureGuard({ state, callMediaSdk, readVisualFrame, createReplacement, configureReplacement, restoreOverlay,
  destroyEntryVisualFilters, clearVisualResyncTimer, clearGameFallbackTimer,
  orderVisualIdsTopToBottom, sendEvent, debugBridgeCatch }) {
  const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  let tail = Promise.resolve();
  function serialize(change) {
    const result = tail.then(change);
    tail = result.catch(() => {});
    return result;
  }

  async function texture(visualId) {
    const reply = await callMediaSdk('ls_visual.CheckVisualTexture', { visualId }, 850).catch(() => null);
    // A timeout is not evidence of a lost texture. Never tear down a working source on it.
    return reply?.textureReady;
  }

  // The SDK can retain the last frame after a source closes. A single readable
  // snapshot is not sufficient evidence when CheckVisualTexture disagrees.
  async function hasMovingFrame(entry) {
    if (entry.windowParam?.minimized) return false;
    try {
      const first = await readVisualFrame(entry.visualId);
      if (!first) return false;
      await sleep(160);
      const second = await readVisualFrame(entry.visualId);
      return Boolean(second && first.length === second.length && !first.equals(second));
    } catch (err) {
      debugBridgeCatch('capture.readVisualFrame', err);
      return false;
    }
  }

  // An unanswered probe is neither a frame nor a confirmed capture failure.
  // Give all sources one shared startup window, stopping as soon as one is ready.
  async function waitForTextures(entries, timeoutMs) {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const checks = await Promise.all(entries.map(entry => texture(entry.visualId)));
      if (checks.includes(true)) return checks;
      if (Date.now() >= deadline) {
        return Promise.all(entries.map(async (entry, i) =>
          await hasMovingFrame(entry) ? true : checks[i]));
      }
      await sleep(100);
    }
  }

  async function dispose(canvasId, entry) {
    const id = entry.visualId;
    clearVisualResyncTimer(id);
    await destroyEntryVisualFilters(entry);
    await callMediaSdk('ls_canvas.RemoveLayers', { canvasId, layerIds: [id] })
      .catch(err => debugBridgeCatch('capture.detach', err));
    await callMediaSdk('ls_visual.Remove', { visualIds: [id] })
      .catch(err => debugBridgeCatch('capture.remove', err));
    state.visualRuntimeState.delete(id);
  }

  // Called inside serialize(): do not publish the replacement until it has a frame.
  async function recover(clientId, entry, { frameChecked = false } = {}) {
    if (!entry || entry.fallbackInFlight || !state.mediaSdkReady || !state.activeCanvasId ||
        state.visualLayerMap.get(clientId) !== entry) return false;
    const canSwitch = ((entry.backend === 'ls_game' || entry.backend === 'ls_game_client_wgc' ||
      entry.method === 'window_gdi_client') && entry.matchedLive && entry.windowParam) ||
      (entry.backend === 'ls_monitor' && entry.monitorType === 1);
    const oldId = entry.visualId;
    if (!canSwitch || await texture(oldId) !== false) return false;
    if (!frameChecked && await hasMovingFrame(entry)) return false;
    const canvasId = state.activeCanvasId;
    const canvasInfo = { canvasId, sceneInfo: { layoutMode: state.activeLayoutMode, sceneId: state.activeSceneId } };
    const current = () => state.activeCanvasId === canvasId && state.visualLayerMap.get(clientId) === entry;
    entry.fallbackInFlight = true;
    let candidate;
    try {
      const created = await createReplacement(entry);
      const id = created?.visualId;
      if (!id || id === oldId) return false;
      candidate = { ...entry, ...created, filterMap: new Map(), clientCrop: null,
        lastCropFrameKey: '', customUniAttrApplied: Boolean(created.uniAttr), fallbackInFlight: false, missedTextures: 0 };
      if (!current()) return false;
      const failures = await attachVisuals(callMediaSdk, canvasInfo, state.usingLayoutScene, [id]);
      if (failures) throw failures.get(id);
      if (state.usingLayoutScene) {
        // Keep the warming texture underneath the current picture and its overlays.
        await callMediaSdk('ls_layout.ResetOrder', {
          canvasInfo, visualIds: orderVisualIdsTopToBottom([id, ...state.activeVisualIds]),
        });
      }
      const [ready] = await waitForTextures([candidate], 1200);
      if (ready !== true || !current()) return false;
      await configureReplacement(candidate);
      if (!current() || await texture(oldId) !== false) return false;
      const ids = state.activeVisualIds.map(v => v === oldId ? id : v);
      if (state.usingLayoutScene) {
        await callMediaSdk('ls_layout.ResetOrder', {
          canvasInfo, visualIds: orderVisualIdsTopToBottom([oldId, ...ids]),
        });
      }
      if (!current()) return false;
      state.visualLayerMap.set(clientId, candidate);
      state.activeVisualIds = ids;
      const active = candidate;
      candidate = null;
      clearGameFallbackTimer(clientId);
      await dispose(canvasId, entry);
      sendEvent('mediasdk.layerUpdated', { id: clientId, sourceWidth: active.sourceWidth,
        sourceHeight: active.sourceHeight, method: active.method });
      return true;
    } catch (err) {
      debugBridgeCatch('capture.recover', err);
      return false;
    } finally {
      entry.fallbackInFlight = false;
      if (candidate) await dispose(canvasId, candidate);
    }
  }

  async function beforeLive(layers, { waitingWindows = [], sourceFailures } = {}) {
    if (!state.activeVisualIds.length) throw new Error('No visible source reached the LIVE canvas. Check Sources.');
    const onCanvas = l => !(l.x >= state.canvasWidth || l.y >= state.canvasHeight ||
      l.x + l.width <= 0 || l.y + l.height <= 0);
    const captures = layers.filter(l => ['game', 'window', 'monitor', 'camera', 'mobile_cast'].includes(l.kind) ||
      (l.kind === 'media' && !state.visualLayerMap.get(String(l.id))?.audioOnly));
    const required = captures.filter(onCanvas);
    if (!(captures.length ? required.length : layers.some(l => {
      const entry = state.visualLayerMap.get(String(l.id));
      return entry && !entry.audioOnly && onCanvas(l);
    }))) {
      throw new Error('The LIVE source is outside the canvas. Unlock it and use Fit to Screen before going LIVE.');
    }
    if (!required.length) return;
    const attached = required.filter(layer => state.visualLayerMap.has(String(layer.id)));
    if (!attached.length) {
      // An overlay can keep the canvas alive even when the actual capture failed.
      const layer = required[0];
      const failure = sourceFailures?.get(String(layer.id));
      if (failure) throw failure;
      const missing = waitingWindows.find(w => w.id === String(layer.id));
      if (missing) throw new Error(`Open ${missing.name} before going LIVE or select another window in Properties.`);
      throw new Error(`No video frame from ${layer.name || layer.kind}. Reselect the source in Properties.`);
    }
    const entries = attached.map(layer => state.visualLayerMap.get(String(layer.id)));
    const checks = await waitForTextures(entries, 3500);
    if (checks.includes(true)) return;
    // Texture reads are independent, but replacements mutate a single ordered canvas.
    for (const [index, ready] of checks.entries()) {
      if (ready !== false) continue;
      if (await recover(String(attached[index].id), entries[index], { frameChecked: true })) return;
    }
    // A source may have started while another one was being recovered.
    const final = await Promise.all(entries.map(entry => texture(entry.visualId)));
    if (final.includes(true)) return;
    const index = final.indexOf(false);
    if (index < 0) {
      throw new Error(`Could not verify video from ${attached[0].name || attached[0].kind}. Wait for the preview, then try again.`);
    }
    const layer = attached[index];
    const hint = {
      window: 'Restore the window or reselect it in Properties.',
      game: 'Restore the game or try Window Capture.',
      camera: 'Close other camera apps and reselect the camera in Properties.',
      monitor: 'Reselect the display in Properties.',
      mobile_cast: 'Reconnect your phone and restart mirroring.',
      media: 'Check playback and reselect the file in Properties.',
    }[layer.kind];
    throw new Error(`No video frame from ${layer.name || layer.kind}. ${hint}`);
  }

  // Report the previous asynchronous check without blocking telemetry on texture reads.
  let screenChecks = null;
  function takeScreenChecks() {
    const result = screenChecks;
    screenChecks = null;
    return result;
  }

  // Inspect layout metadata, never pull full frames to look for an overlay.
  // Transparent alerts can be intentionally idle. Reapply only confirmed changes.
  const overlays = new Set(['browser', 'image', 'text', 'slideshow', 'color', 'alert_box']);
  let nextAudit = 0;
  let auditing = false;
  let lastWarning = '';
  async function auditProgram(started = false) {
    if (auditing || !state.isStreaming || !state.usingLayoutScene || !state.activeCanvasId ||
        (!started && Date.now() < nextAudit)) return;
    const entries = [...state.visualLayerMap].filter(([, e]) => overlays.has(e.kind) && e.layer?.visible !== false);
    if (!entries.length) return;
    const stream = state.activeStreamId;
    const canvasId = state.activeCanvasId;
    const revision = state.lastSceneSyncAt;
    const canvasInfo = {canvasId, sceneInfo: {layoutMode: state.activeLayoutMode, sceneId: state.activeSceneId}};
    const current = () => state.isStreaming && state.activeStreamId === stream && state.activeCanvasId === canvasId &&
      state.lastSceneSyncAt === revision && entries.every(([id, e]) => state.visualLayerMap.get(id) === e);
    auditing = true;
    nextAudit = Date.now() + 8000;
    if (started) lastWarning = '';
    let affected = entries[0];
    try {
      const reply = await callMediaSdk('ls_layout.EnumVisuals', { canvasInfo }, 1500);
      if (!current()) return;
      if (!Array.isArray(reply?.visualInfos)) return;
      const present = new Map(reply.visualInfos.map(v => [String(v.visualId), v]));
      const missing = entries.filter(([,e]) => !present.has(String(e.visualId)));
      const hidden = entries.filter(([,e]) => present.get(String(e.visualId))?.visualUniAttr?.visible === false);
      if (!started && !state.orderDirty && !missing.length && !hidden.length) {
        lastWarning = '';
        return;
      }
      await serialize(async () => {
        if (!current()) return;
        if (missing.length) {
          affected = missing[0];
          const ids = missing.map(([,e]) => e.visualId);
          const failures = await attachVisuals(callMediaSdk, canvasInfo, true, ids);
          if (!current()) return;
          if (failures?.size) throw failures.values().next().value;
          const absent = await missingVisuals(callMediaSdk, canvasInfo, ids);
          if (absent?.length) throw new Error('Overlay still missing from LIVE Program.');
        }
        for (const pair of [...missing, ...hidden]) {
          if (!current()) return;
          affected = pair;
          await restoreOverlay(pair[1]);
        }
        if (!current()) return;
        if (state.activeVisualIds.length > 1) {
          state.orderDirty = true;
          const order = await callMediaSdk('ls_layout.ResetOrder', {
            canvasInfo, visualIds: orderVisualIdsTopToBottom(state.activeVisualIds),
          });
          if (order?.moreVisualIds?.length || order?.lessVisualIds?.length)
            throw new Error('Cannot confirm LIVE Program layer order.');
          state.orderDirty = false;
        }
        lastWarning = '';
      });
    } catch (err) {
      if (!current()) return;
      const message = 'LIVE overlay check failed: ' + err.message;
      if (message !== lastWarning) sendEvent('bridge.warn', {stage:'createVisual', layerId:affected[0], message});
      lastWarning = message;
    } finally {
      auditing = false;
    }
  }

  let checking = false;
  function monitor() {
    if (checking || !state.isStreaming) return;
    checking = true;
    const counts = { ready: 0, missing: 0, unknown: 0 };
    screenChecks = counts;
    // Telemetry runs every few seconds. Only attempt a swap on sustained loss, never on a dark scene.
    const checks = [auditProgram()];
    for (const [id, entry] of state.visualLayerMap) {
      if (!['ls_game', 'ls_monitor', 'ls_window', 'ls_game_client_wgc'].includes(entry.backend)) continue;
      counts.unknown++;
      checks.push(texture(entry.visualId).then(async ready => {
        if (!state.isStreaming || state.visualLayerMap.get(id) !== entry) return;
        if (screenChecks === counts && typeof ready === 'boolean') {
          counts.unknown--;
          if (ready) counts.ready++;
          else counts.missing++;
        }
        entry.missedTextures = ready === false ? (entry.missedTextures || 0) + 1 : 0;
        if (entry.missedTextures !== 2) return;
        await serialize(async () => {
          if (!state.isStreaming || state.visualLayerMap.get(id) !== entry) return;
          const moving = await hasMovingFrame(entry);
          if (!state.isStreaming || state.visualLayerMap.get(id) !== entry) return;
          if (moving) {
            if (screenChecks === counts) {
              counts.missing--;
              counts.ready++;
            }
            entry.missedTextures = 0;
            return;
          }
          if (!await recover(id, entry, { frameChecked: true }) && await texture(entry.visualId) === false) {
            sendEvent('bridge.warn', { stage: 'createVisual', layerId: id, message: 'LIVE capture has no frames' });
          }
        });
      }));
    }
    return Promise.all(checks).catch(err => debugBridgeCatch('capture.monitor', err))
      .finally(() => { checking = false; });
  }

  return { serialize, recover, beforeLive, monitor, auditProgram, takeScreenChecks };
}

module.exports = { createCaptureGuard, hasSentVideo };
