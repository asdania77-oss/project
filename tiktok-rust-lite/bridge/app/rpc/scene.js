'use strict';

const visuals = require('../runtime/visual_sources.js');
const capture = require('../runtime/audio_capture.js');
const ipcBrowser = require('../protocol/ipc_browser.js');
const sceneVisual = require('../protocol/scene_visual.js');

function resolveImageLayerPath(layer) {
  if (!layer || typeof layer !== 'object') return '';
  const payload = layer.payload && typeof layer.payload === 'object' ? layer.payload : null;
  return String(layer.imagePath || (payload && payload.path) || '').trim();
}

function readImageFileStat(fsMod, filePath) {
  if (!filePath || !fsMod || typeof fsMod.statSync !== 'function') return null;
  try {
    const st = fsMod.statSync(filePath);
    if (!st || (typeof st.isFile === 'function' && !st.isFile())) return null;
    return {
      mtimeMs: Number(st.mtimeMs) || 0,
      size: Number(st.size) || 0,
    };
  } catch {
    return null;
  }
}

function didImageStatChange(prevStat, nextStat) {
  if (!nextStat) return false;
  if (!prevStat) return true;
  return prevStat.mtimeMs !== nextStat.mtimeMs || prevStat.size !== nextStat.size;
}

function buildLayerFilterSignature(filters) {
  return JSON.stringify(Array.isArray(filters) ? filters : []);
}

function isMediaVisualEntry(entry) {
  return Boolean(
    entry &&
      (entry.backend === 'ls_fav' || entry.backend === 'ls_media' || entry.kind === 'media')
  );
}

function isSourceIdReferencedInState(stateObj, sourceId) {
  const target = String(sourceId || '').trim();
  if (!target || target === '0' || !stateObj) return false;
  if (stateObj.visualLayerMap) {
    for (const cur of stateObj.visualLayerMap.values()) {
      if (cur && String(cur.sourceId || '') === target) return true;
    }
  }
  if (stateObj.pendingTransitionCleanups) {
    for (const pending of stateObj.pendingTransitionCleanups.values()) {
      for (const [, vEntry] of pending?.visualEntries || []) {
        if (vEntry && String(vEntry.sourceId || '') === target) return true;
      }
    }
  }
  return false;
}

module.exports = function createSceneRpcHandlers(ctx) {
  const {
    analyzeBitmapPixels,
    app,
    applyLayoutCanvasViewport,
    buildSceneLayerSignature,
    buildVisualUniAttrForEntry,
    callMediaSdk,
    cleanupDeferredTransitionScene,
    clearGameFallbackTimer,
    clearVisualResyncTimer,
    createVisualForLayer,
    destroyBrowserSource,
    destroyEntryVisualFilters,
    electron,
    elevateMediaProcessPriorities,
    ensureCanvasReady,
    ensureCanvasTransitionFilter,
    ensureHeadlessSharedTextureSurface,
    enumerateMediaEncoders,
    fallbackStuckGameVisualsToWindowWgc,
    filterEnumeratedAppAudios,
    flushAllDeferredTransitionScenes,
    fs,
    initMediaSdk,
    isDefaultAudioDeviceId,
    isProcessPidAlive,
    layoutCanvasId,
    mergeCaptureWindows,
    nativeImage,
    normalizeAecOption,
    normalizeAudioOptions,
    orderVisualIdsTopToBottom,
    path,
    recordAppliedVisualUniAttr,
    refreshVisualClientCrop,
    resolveAppAudioTarget,
    resolveAndSyncMonitorDevice,
    resolveAudioDeviceForChannel,
    resolveLiveWindowParam,
    scheduleWindowFallback,
    sendEvent,
    shouldUseMediaSdkSceneTransition,
    state,
    syncVisualFiltersForEntry,
    takeMediaSdkSnapshot,
    userDataDir,
    waitForActiveVisualTextures,
  } = ctx;

  const warnScene = (stage, err, extra = {}) => {
    sendEvent('bridge.warn', {
      stage,
      ...extra,
      message: String(err),
    });
  };

  // Follow the layer box with the browser capture resolution/zoom (the CSS
  // viewport stays at the logical source size) and record the real capture
  // texture size on the entry, so the transform built right after maps that
  // texture exactly into the layer rect instead of the logical size.
  // syncDisplayScale itself is hysteretic, so drag-rate calls stay cheap and
  // only restart capture on a material size change.
  const syncBrowserCaptureScale = (clientId, entry, layer) => {
    if (!entry || entry.backend !== 'ls_browser') return;
    const rec = state.browserWindows.get(clientId);
    if (!rec) return;
    rec.setAutoFit?.(Boolean(layer?.payload?.autoFitBounds));
    const plan = rec.syncDisplayScale?.(layer);
    if (plan && Number(plan.width) >= 16 && Number(plan.height) >= 16) {
      entry.captureWidth = Number(plan.width);
      entry.captureHeight = Number(plan.height);
      entry.captureZoom = Number(plan.zoom) || 1;
    }
  };

  // Use the same sources for detection and attachment. Some OpenGL/SDL
  // windows only appear in the native Windows picker, not in EnumGames.
  async function windowLists(nativeWindows) {
    const [windows, games] = await Promise.all([
      callMediaSdk('ls_window.EnumWindows', { includeMinimized: true, showIcon: false })
        .catch(() => null),
      callMediaSdk('ls_game.EnumGames', { showIcon: false }).catch(() => null),
    ]);
    const liveWindowList = windows?.windowParams || [];
    const liveGameList = games?.gameParams || [];
    return { liveWindowList, liveGameList,
      combinedWindows: [...liveGameList, ...liveWindowList, ...(nativeWindows || [])] };
  }

  // Preview snapshot guard (Mobile Cast / camera / media fallback):
  // coalesce concurrent identical requests, serve a <90ms cached frame
  // instead of re-snapshotting, and back off exponentially on failure
  // (250ms -> 4s) so a broken snapshot path is not retried at the
  // caller's full preview rate. Success resets the backoff at once.
  let previewSnapInFlight = null;
  let previewSnapFailStreak = 0;
  let previewSnapRetryAt = 0;
  let previewSnapCache = null;

  return {
  'mediasdk.probeWindows': async ({ waitingWindows, nativeWindows }) => {
    const { combinedWindows } = await windowLists(nativeWindows);
    return { found: waitingWindows.some(w => resolveLiveWindowParam(w.payload, combinedWindows).matchedLive) };
  },

  'mediasdk.listSources': async (params) => {
    await initMediaSdk();
    const [
      monitors,
      games,
      windows,
      cameras,
      encoders,
      mics,
      defIn,
      speakers,
      defOut,
      appAudiosRaw,
      appAudioSupportRes,
      bonjourInstalled,
    ] = await Promise.all([
      callMediaSdk('ls_monitor.EnumMonitors', {}).catch(() => ({ monitorParam: [] })),
      callMediaSdk('ls_game.EnumGames', { showIcon: false }).catch(() => ({ gameParams: [] })),
      callMediaSdk('ls_window.EnumWindows', {
        includeMinimized: true,
        showIcon: false,
      }).catch(() => ({ windowParams: [] })),
      // Avoid starting the DirectShow helper for installs without Camera support.
      params?.includeCameras === false
        ? { devices: [] }
        : callMediaSdk('ls_camera.EnumInputs', {}).catch(() => ({ devices: [] })),
      enumerateMediaEncoders(),
      callMediaSdk('ls_audio.EnumCaptureAudio', {}).catch(() => null),
      callMediaSdk('ls_audio.GetDefaultInput', {}).catch(() => null),
      callMediaSdk('ls_audio.EnumRenderAudio', {}).catch(() => null),
      callMediaSdk('ls_audio.GetDefaultOutput', {}).catch(() => null),
      callMediaSdk('ls_audio.EnumAppAudio', {}).catch(() => ({ audioDevices: [] })),
      callMediaSdk('ls_audio.SystemSupportAppAudio', {}).catch(() => ({ support: false })),
      fs.existsSync(path.resolve(__dirname, '../../../.mobile_cast_installed'))
        ? visuals.checkBonjour(callMediaSdk).catch(() => null)
        : null,
    ]);

    const { audioEncoders, videoEncoders } = encoders;
    const defaultMicDevice = (defIn && defIn.audioDevice && defIn.audioDevice.id && defIn.audioDevice) || null;
    const defaultSpeakerDevice =
      (defOut && defOut.audioDevice && defOut.audioDevice.id && defOut.audioDevice) || null;

    let micList =
      mics && Array.isArray(mics.audioDevices) && mics.audioDevices.length > 0
        ? mics.audioDevices
        : defaultMicDevice
          ? [defaultMicDevice]
          : [];

    let speakerList =
      speakers && Array.isArray(speakers.audioDevices) && speakers.audioDevices.length > 0
        ? speakers.audioDevices
        : defaultSpeakerDevice
          ? [defaultSpeakerDevice]
          : [];

    const defaultMicId = defaultMicDevice ? String(defaultMicDevice.id) : '';
    const defaultSpeakerId = defaultSpeakerDevice ? String(defaultSpeakerDevice.id) : '';
    const appAudioSupported = Boolean(appAudioSupportRes && appAudioSupportRes.support);
    const appAudios = filterEnumeratedAppAudios(
      (appAudiosRaw && appAudiosRaw.audioDevices) || []
    );

    // Merge gameParams + windowParams so EVERY open and minimized game/window is detectable
    // in both Game Capture (games prioritized at top) and Window Capture, just like OBS Studio.
    const rawGames = (games && games.gameParams) || [];
    const rawWindows = (windows && windows.windowParams) || [];
    const gameList = mergeCaptureWindows(rawGames, rawWindows);
    const windowList = mergeCaptureWindows(rawWindows, rawGames);

    return {
      monitors: monitors.monitorParam || [],
      games: gameList,
      windows: windowList,
      cameras: cameras.devices || [],
      microphones: micList,
      speakers: speakerList,
      appAudios,
      defaultMicId,
      defaultSpeakerId,
      appAudioSupported,
      bonjourInstalled,
      videoEncoders,
      audioEncoders,
      bridgePid: process.pid,
      mediaServerPid: state.mediaServerPid,
    };
  },

  // Full OBS Studio multi-layer scene + multi-channel audio mixer synchronizer
  'mediasdk.syncObsScene': async function syncScene(params, rebuilt = false) {
    const width = Number(params.width) || 1920;
    const height = Number(params.height) || 1080;
    const fps = Number(params.fps) || 60;
    const layoutMode = height > width ? 1 : 0;
    const previewEnabled = Boolean(params.previewEnabled);
    const desiredClientSceneId = params.sceneId ? String(params.sceneId) : '';
    if (params.transition && typeof params.transition === 'object') {
      state.activeTransitionConfig = { ...params.transition };
    }

    await initMediaSdk({ width, height, fps });
    elevateMediaProcessPriorities();
    // Select the display size before the first viewport request. Keep a confirmed
    // surface stable during preflight so the editor's handle stays valid.
    if (!params.prepareLive || !state.stTextureId) {
      state.compactPreview = params.compactPreview === true;
    }
    await ensureCanvasReady(width, height, fps, layoutMode);
    const flushDeferredModeSwitch = async () => {
      if (state.deferredModeSwitchCanvasId) {
        const deferredCid = state.deferredModeSwitchCanvasId;
        state.deferredModeSwitchCanvasId = null;
        await cleanupDeferredTransitionScene(deferredCid).catch(() => {});
      }
    };

    try {
    state.previewEnabled = previewEnabled;
    // Run STService shared-texture negotiation concurrently with layer creation so adding a
    // Browser Source spawns its offscreen BrowserWindow immediately without waiting on STService.
    const stSurfacePromise = ensureHeadlessSharedTextureSurface(width, height).catch(() => false);

    // Detach hidden sources, including flattened group and nested scene children.
    // A visibility flag alone can leave the last captured texture on the canvas.
    const desiredLayers = Array.isArray(params.layers)
      ? params.layers.filter((layer) => layer.visible !== false)
      : [];
    const desiredIds = new Set(desiredLayers.map((l) => String(l.id)));
    const desiredAudios = Array.isArray(params.audioChannels) ? params.audioChannels : [];

    // Real MediaSDK dual-scene GPU transition when switching to a different scene with a non-Cut transition.
    // Verified against TikTok LIVE Studio 1.41.2 (8504.a255e9e0.js): attach CANVAS_FILTER_TRANSITION
    // to both outgoing & incoming canvases, populate incoming canvas, then call ls_layout.SwitchScene.
    let pendingSceneSwitchTransition = null;
    if (
      shouldUseMediaSdkSceneTransition({
        fromClientSceneId: state.activeClientSceneId,
        toClientSceneId: desiredClientSceneId,
        fromLayoutMode: state.activeLayoutMode,
        toLayoutMode: layoutMode,
        usingLayoutScene: state.usingLayoutScene,
        hasActiveCanvas: Boolean(state.activeCanvasId),
        transition: state.activeTransitionConfig,
      })
    ) {
      await flushAllDeferredTransitionScenes();
      const oldSceneId = state.activeSceneId;
      const oldCanvasId = state.activeCanvasId;
      const oldLayoutMode = state.activeLayoutMode;
      const nextSdkSceneId = `obs_scene_${layoutMode}_${++state.sceneSwitchSeq}`;
      const sc = await callMediaSdk('ls_layout.CreateScene', {
        sceneInfo: { layoutMode, sceneId: nextSdkSceneId },
      });
      const newCanvasId = layoutCanvasId(sc, layoutMode);
      const newSceneId = sc?.sceneId ? String(sc.sceneId) : nextSdkSceneId;
      if (!newCanvasId) {
        await callMediaSdk('ls_layout.RemoveScene', {
          sceneInfos: [{ layoutMode, sceneId: newSceneId }],
        }).catch((err) => warnScene('removeIncompleteTransitionScene', err));
        throw new Error('MediaSDK did not provide an incoming canvas for the configured scene transition.');
      }
      let filterId;
      try {
        filterId = await ensureCanvasTransitionFilter(state.activeTransitionConfig, [
          oldCanvasId,
          newCanvasId,
        ]);
        if (!filterId) {
          throw new Error('MediaSDK did not attach the configured scene transition filter.');
        }
      } catch (err) {
        await callMediaSdk('ls_layout.RemoveScene', {
          sceneInfos: [{ layoutMode, sceneId: newSceneId }],
        }).catch((cleanupErr) => warnScene('removeFailedTransitionScene', cleanupErr));
        throw new Error(`Could not apply the configured scene transition: ${err}`);
      }

      // The outgoing and incoming canvases cannot own the same camera, or two incompatible CastMate protocols.
      // Same-signature Mobile Cast receivers stay in `retainedOldEntries` so the incoming canvas can
      // `ls_layout.CloneVisual` the live Bytelink source without dropping USB/AirPlay mirroring.
      const incomingCastLayers = desiredLayers.filter(
        (l) => String(l.kind || '').trim().toLowerCase() === 'mobile_cast'
      );
      const incomingCast = incomingCastLayers.length > 0;
      const incomingCastSigs = new Set(incomingCastLayers.map((l) => buildSceneLayerSignature(l)));
      const incomingCameraKeys = new Set(
        desiredLayers
          .filter((l) => String(l.kind || '').trim().toLowerCase() === 'camera')
          .map((l) => String(l.sourceKey || ''))
      );
      const retainedOldEntries = [];
      const releaseOldIds = [];
      for (const [cid, entry] of state.visualLayerMap.entries()) {
        const incompatibleCast =
          entry.kind === 'mobile_cast' &&
          incomingCast &&
          !(state.usingLayoutScene && incomingCastSigs.has(entry.signature));
        if (incompatibleCast ||
            (entry.kind === 'camera' && incomingCameraKeys.has(String(entry.layer?.sourceKey || '')))) {
          if (entry.backend === 'ls_bytelink') {
            state.lastBytelinkDestroyAt = Date.now();
            state.lastMobileCastStatus = null;
          }
          clearVisualResyncTimer(entry.visualId);
          await destroyEntryVisualFilters(entry).catch(() => {});
          releaseOldIds.push(entry.visualId);
          state.visualRuntimeState.delete(entry.visualId);
        } else {
          retainedOldEntries.push([cid, entry]);
        }
      }
      if (releaseOldIds.length > 0) {
        await callMediaSdk('ls_canvas.RemoveLayers', {
          canvasId: oldCanvasId,
          layerIds: releaseOldIds,
        }).catch(() => {});
        await callMediaSdk('ls_visual.Remove', {
          visualIds: releaseOldIds,
        }).catch(() => {});
      }

      state.activeSceneId = newSceneId;
      state.activeCanvasId = newCanvasId;
      state.activeLayoutMode = layoutMode;
      state.visualLayerMap = new Map();
      await applyLayoutCanvasViewport(width, height).catch((err) =>
        warnScene('applyLayoutCanvasViewport', err)
      );

      const durMs = Math.max(
        50,
        Math.min(5000, Math.round(Number(state.activeTransitionConfig?.durationMs) || 300))
      );
      pendingSceneSwitchTransition = {
        newSceneId,
        layoutMode,
        durMs,
        outgoing: {
          sceneId: oldSceneId,
          canvasId: oldCanvasId,
          layoutMode: oldLayoutMode,
          visualEntries: retainedOldEntries,
          filterId,
        },
      };
    }

    const discardIncomingScene = async () => {
      if (!pendingSceneSwitchTransition) return;
      const { outgoing } = pendingSceneSwitchTransition;
      for (const [, vEntry] of outgoing.visualEntries || []) {
        if (vEntry && vEntry.clonedToVisualId) {
          vEntry.clonedToVisualId = null;
        }
      }
      const failed = String(state.activeCanvasId);
      state.pendingTransitionCleanups.set(failed, {
        sceneId: state.activeSceneId, canvasId: state.activeCanvasId,
        layoutMode: state.activeLayoutMode, visualEntries: [...state.visualLayerMap],
        filterId: outgoing.filterId,
      });
      state.activeSceneId = outgoing.sceneId;
      state.activeCanvasId = outgoing.canvasId;
      state.activeLayoutMode = outgoing.layoutMode;
      state.visualLayerMap = new Map(outgoing.visualEntries);
      state.activeVisualIds = outgoing.visualEntries.map(([, entry]) => entry.visualId);
      await cleanupDeferredTransitionScene(failed);
      await applyLayoutCanvasViewport(width, height);
    };

    // Apply configured audio monitoring output device before creating Mobile Cast / Media layers
    if (params.monitorDeviceId !== undefined && typeof resolveAndSyncMonitorDevice === 'function') {
      await resolveAndSyncMonitorDevice(params.monitorDeviceId);
    }

    // 1. Remove layers no longer in the active scene (only when updating the same canvas in-place)
    const toRemoveVisuals = [];
    const removedSourceIds = [];
    for (const [clientId, entry] of state.visualLayerMap.entries()) {
      if (!desiredIds.has(clientId)) {
        if (entry.backend === 'ls_bytelink') {
          state.lastBytelinkDestroyAt = Date.now();
          state.lastMobileCastStatus = null;
        }
        clearGameFallbackTimer(clientId);
        clearVisualResyncTimer(entry.visualId);
        await destroyEntryVisualFilters(entry);
        toRemoveVisuals.push(entry.visualId);
        destroyBrowserSource(clientId, { deleteFiles: entry.kind === 'browser' });
        state.visualRuntimeState.delete(entry.visualId);
        if (state.rawAudioPeaks && entry.visualId) {
          state.rawAudioPeaks.delete(String(entry.visualId));
        }
        if (entry.sourceId) {
          removedSourceIds.push(String(entry.sourceId));
        }
        state.visualLayerMap.delete(clientId);
      }
    }
    if (state.rawAudioPeaks && removedSourceIds.length > 0) {
      for (const sid of removedSourceIds) {
        if (!isSourceIdReferencedInState(state, sid)) {
          state.rawAudioPeaks.delete(sid);
        }
      }
    }
    if (toRemoveVisuals.length > 0 && state.activeCanvasId) {
      await callMediaSdk('ls_canvas.RemoveLayers', {
        canvasId: state.activeCanvasId,
        layerIds: toRemoveVisuals,
      }).catch(() => {
        // Best-effort cleanup: removed layers may already be detached from canvas.
      });
      await callMediaSdk('ls_visual.Remove', {
        visualIds: toRemoveVisuals,
      }).catch(() => {
        // Best-effort cleanup: removed visuals may already be destroyed.
      });
    }

    const needsMonitors = desiredLayers.some((l) => {
      if (String(l.kind || 'monitor').trim().toLowerCase() !== 'monitor') return false;
      const ex = state.visualLayerMap.get(String(l.id));
      return !ex || ex.signature !== buildSceneLayerSignature(l);
    });
    const needsCameras = desiredLayers.some((l) => {
      if (String(l.kind || '').trim().toLowerCase() !== 'camera') return false;
      const ex = state.visualLayerMap.get(String(l.id));
      return !ex || ex.signature !== buildSceneLayerSignature(l);
    });
    const hasAppAudio = desiredAudios.some(
      (a) => a && String(a.kind || '').trim().toLowerCase() === 'app'
    );
    const needsWindows =
      hasAppAudio ||
      desiredLayers.some((l) => {
        const k = String(l.kind || '').trim().toLowerCase();
        return k === 'window' || k === 'game';
      });
    const needsDefaultMic = desiredAudios.some((a) => {
      if (!a) return false;
      const k = String(a.kind || 'mic').trim().toLowerCase();
      return k !== 'speaker' && k !== 'app' && isDefaultAudioDeviceId(a.device && a.device.id);
    });
    const needsDefaultSpeaker = desiredAudios.some((a) => {
      if (!a) return false;
      const k = String(a.kind || 'mic').trim().toLowerCase();
      return k === 'speaker' && isDefaultAudioDeviceId(a.device && a.device.id);
    });

    const [
      enumMonResp,
      enumCamResp,
      { liveWindowList, liveGameList, combinedWindows },
      enumAppAudioResp,
      defInResp,
      defOutResp,
    ] = await Promise.all([
      needsMonitors
        ? callMediaSdk('ls_monitor.EnumMonitors', {}).catch(() => ({ monitorParam: [] }))
        : Promise.resolve({ monitorParam: [] }),
      needsCameras
        ? callMediaSdk('ls_camera.EnumInputs', {}).catch(() => ({ devices: [] }))
        : Promise.resolve({ devices: [] }),
      needsWindows ? windowLists(params.nativeWindows) : { combinedWindows: [] },
      hasAppAudio
        ? callMediaSdk('ls_audio.EnumAppAudio', {}).catch(() => ({ audioDevices: [] }))
        : Promise.resolve({ audioDevices: [] }),
      needsDefaultMic
        ? callMediaSdk('ls_audio.GetDefaultInput', {}).catch(() => null)
        : Promise.resolve(null),
      needsDefaultSpeaker
        ? callMediaSdk('ls_audio.GetDefaultOutput', {}).catch(() => null)
        : Promise.resolve(null),
    ]);

    const waitingWindows = [];
    const liveSources = {
      monitors: enumMonResp && Array.isArray(enumMonResp.monitorParam) ? enumMonResp.monitorParam : [],
      cameras: enumCamResp && Array.isArray(enumCamResp.devices) ? enumCamResp.devices : [],
    };

    // 2. Create or update each layer in Z-order (bottom to top)
    const orderedVisualIds = [];
    const newlyAddedVisuals = [];
    const claimedCloneOriginVisualIds = new Set();
    const sourceFailures = new Map();
    const sourceFailed = (layer, err) => {
      sourceFailures.set(String(layer.id), new Error(`${layer.name || layer.kind}: ${err.message || err}`));
      warnScene('createVisual', err, { layerId: String(layer.id) });
    };

    for (const layer of desiredLayers) {
      const clientId = String(layer.id);
      const normKind = String(layer.kind || 'monitor').trim().toLowerCase();
      const sig = buildSceneLayerSignature(layer);

      let existing = state.visualLayerMap.get(clientId);
      const target = normKind === 'game' || normKind === 'window'
        ? resolveLiveWindowParam(layer.payload, combinedWindows) : null;
      const unavailable = target && !target.matchedLive;
      const reopened = existing && target?.matchedLive &&
        (String(existing.windowParam?.hwnd) !== String(target.windowParam.hwnd) ||
         String(existing.windowParam?.pid) !== String(target.windowParam.pid));

      const isImageKind = ipcBrowser.isImageBackedLayerKind(normKind);
      const resolvedImagePath = isImageKind ? resolveImageLayerPath(layer) : '';
      const nextImageStat = resolvedImagePath ? readImageFileStat(fs, resolvedImagePath) : null;
      const canReloadImageInPlace = Boolean(
        existing &&
          existing.backend === 'ls_image' &&
          existing.kind !== 'browser' &&
          existing.kind === normKind &&
          isImageKind &&
          existing.visualId &&
          existing.sourceId &&
          existing.sourceId !== '0' &&
          resolvedImagePath &&
          buildLayerFilterSignature(existing.layer && existing.layer.filters) ===
            buildLayerFilterSignature(layer.filters) &&
          // A color-keyed image renders in the Chromium keying window;
          // swapping the raw file into its ls_image slot would drop
          // the key. Recreate instead.
          !sceneVisual.layerColorKeySpec(layer) &&
          !unavailable &&
          !reopened
      );
      const imageChangedOnDisk =
        canReloadImageInPlace &&
        existing.signature === sig &&
        didImageStatChange(existing.imageStat, nextImageStat);

      if (existing && canReloadImageInPlace && (existing.signature !== sig || imageChangedOnDisk)) {
        try {
          if (
            !nextImageStat &&
            fs &&
            typeof fs.existsSync === 'function' &&
            !fs.existsSync(resolvedImagePath)
          ) {
            throw new Error(`Image file not found: ${resolvedImagePath}`);
          }
          // Swap the image source in-place via replaceImageSource (CreateSource + UpdateLayerSource +
          // DestorySource) rather than ls_image.SetFile, which MediaSDK 1.41.2 acknowledges even when
          // MediaSourceResetFile skips/fails on overwritten same-path PNGs (text_<id>.png, color_<id>.png).
          await visuals.replaceImageSource(callMediaSdk, existing, resolvedImagePath);
          existing.signature = sig;
          existing.imageStat = readImageFileStat(fs, resolvedImagePath) || nextImageStat;
          if (Number(layer.sourceWidth) > 0) {
            existing.sourceWidth = Number(layer.sourceWidth);
          }
          if (Number(layer.sourceHeight) > 0) {
            existing.sourceHeight = Number(layer.sourceHeight);
          }
        } catch {
          // Force clean destroy + recreate fallback below when in-place reload fails.
          existing.signature = '';
        }
      }

      if (existing && (existing.signature !== sig || unavailable || reopened)) {
        const oldSourceId = existing.sourceId ? String(existing.sourceId) : '';
        if (existing.backend === 'ls_bytelink') {
          state.lastBytelinkDestroyAt = Date.now();
          state.lastMobileCastStatus = null;
        }
        clearGameFallbackTimer(clientId);
        clearVisualResyncTimer(existing.visualId);
        await destroyEntryVisualFilters(existing);
        await callMediaSdk('ls_canvas.RemoveLayers', {
          canvasId: state.activeCanvasId,
          layerIds: [existing.visualId],
        }).catch(() => {
          // Best-effort cleanup before recreating layer after signature change.
        });
        await callMediaSdk('ls_visual.Remove', {
          visualIds: [existing.visualId],
        }).catch(() => {
          // Best-effort cleanup before recreating layer after signature change.
        });
        destroyBrowserSource(clientId);
        state.visualRuntimeState.delete(existing.visualId);
        if (state.rawAudioPeaks && existing.visualId) {
          state.rawAudioPeaks.delete(String(existing.visualId));
        }
        state.visualLayerMap.delete(clientId);
        if (state.rawAudioPeaks && oldSourceId && !isSourceIdReferencedInState(state, oldSourceId)) {
          state.rawAudioPeaks.delete(oldSourceId);
        }
        existing = null;
      }

      if (unavailable) {
        const payload = target.windowParam;
        if (!payload.executeName && !payload.titleName && !payload.hwnd) {
          sourceFailed(layer, new Error('Select a window in Properties.'));
        } else {
          waitingWindows.push({ id: clientId, name: layer.name || payload.titleName || payload.executeName, payload });
        }
        continue;
      }
      if (!existing) {
        try {
          if (normKind === 'mobile_cast' && [...state.visualLayerMap.values()].some(e => e.backend === 'ls_bytelink')) {
            throw new Error('Only one Mobile Cast receiver can run at a time. Hide the other phone source first.');
          }
          let created = null;
          if (normKind === 'mobile_cast' && state.usingLayoutScene) {
            let reusableCast = null;
            const searchPools = [];
            if (pendingSceneSwitchTransition?.outgoing?.visualEntries) {
              searchPools.push(pendingSceneSwitchTransition.outgoing.visualEntries);
            }
            for (const pending of state.pendingTransitionCleanups.values()) {
              if (pending?.visualEntries) searchPools.push(pending.visualEntries);
            }
            for (const pool of searchPools) {
              for (const [, cand] of pool) {
                if (cand && cand.backend === 'ls_bytelink' && cand.signature === sig && cand.visualId) {
                  reusableCast = cand;
                  break;
                }
              }
              if (reusableCast) break;
            }
            if (reusableCast) {
              const liveLayer =
                reusableCast.sourceWidth >= 16 && reusableCast.sourceHeight >= 16
                  ? { ...layer, sourceWidth: reusableCast.sourceWidth, sourceHeight: reusableCast.sourceHeight }
                  : layer;
              const cloneAttr = buildVisualUniAttrForEntry(
                { ...reusableCast, layer: liveLayer },
                liveLayer,
                width,
                height,
                fps
              );
              const cloned = await callMediaSdk('ls_layout.CloneVisual', {
                originVisualId: reusableCast.visualId,
                visualUniAttr: cloneAttr,
              }).catch(() => null);
              if (cloned?.targetVisualId && cloned.targetVisualId !== '0') {
                const clonedVid = String(cloned.targetVisualId);
                reusableCast.clonedToVisualId = clonedVid;
                const payload = layer.payload && typeof layer.payload === 'object' ? layer.payload : {};
                const protocol = Number(payload.protocol ?? 1);
                const castName =
                  String(payload.castName || '').trim() ||
                  (protocol % 2 ? 'TTLiveStudioIOS' : 'TTLiveStudioAndroid');
                const carriedStatus =
                  state.lastMobileCastStatus && state.lastMobileCastStatus.protocol === protocol
                    ? { ...state.lastMobileCastStatus, castName }
                    : {
                        protocol,
                        state: 'waiting',
                        eventCode: 0,
                        deviceModel: '',
                        reason: '',
                        message: '',
                        castName,
                      };
                state.lastMobileCastStatus = carriedStatus;
                sendEvent('mobile_cast.status', {
                  layerId: clientId,
                  ...carriedStatus,
                });
                created = {
                  visualId: clonedVid,
                  sourceId: reusableCast.sourceId,
                  effectiveType: 9,
                  backend: 'ls_bytelink',
                  method: 'mobile_cast',
                  windowParam: null,
                  matchedLive: true,
                  sourceWidth: Number(reusableCast.sourceWidth) || Number(layer.sourceWidth) || 720,
                  sourceHeight: Number(reusableCast.sourceHeight) || Number(layer.sourceHeight) || 1280,
                  uniAttr: cloneAttr,
                };
              }
            }
            // If CloneVisual was unavailable or signature differed, release any deferred old CastMate
            // receiver before opening a new one so two receivers never collide on the USB/AirPlay port.
            if (!created && state.deferredModeSwitchCanvasId) {
              await flushDeferredModeSwitch();
            }
          } else if (
            normKind === 'media' &&
            state.usingLayoutScene &&
            !sceneVisual.shouldRestartMediaOnActive(layer)
          ) {
            let reusableMedia = null;
            const searchPools = [];
            if (pendingSceneSwitchTransition?.outgoing?.visualEntries) {
              searchPools.push(pendingSceneSwitchTransition.outgoing.visualEntries);
            }
            if (state.pendingTransitionCleanups) {
              for (const pending of state.pendingTransitionCleanups.values()) {
                if (pending?.visualEntries) searchPools.push(pending.visualEntries);
              }
            }
            for (const pool of searchPools) {
              for (const [, cand] of pool) {
                if (
                  isMediaVisualEntry(cand) &&
                  cand.signature === sig &&
                  cand.visualId &&
                  // Color-key media is a Chromium capture visual;
                  // CloneVisual over it is unproven, recreate instead.
                  !cand.colorKey &&
                  !sceneVisual.layerColorKeySpec(layer) &&
                  !sceneVisual.shouldRestartMediaOnActive(cand.layer) &&
                  !claimedCloneOriginVisualIds.has(String(cand.visualId))
                ) {
                  reusableMedia = cand;
                  break;
                }
              }
              if (reusableMedia) break;
            }
            if (reusableMedia) {
              const cloneAttr = buildVisualUniAttrForEntry(
                { ...reusableMedia, layer },
                layer,
                width,
                height,
                fps
              );
              const cloned = await callMediaSdk('ls_layout.CloneVisual', {
                originVisualId: reusableMedia.visualId,
                visualUniAttr: cloneAttr,
              }).catch(() => null);
              const clonedVid =
                cloned && cloned.targetVisualId ? String(cloned.targetVisualId).trim() : '';
              if (clonedVid && clonedVid !== '0') {
                claimedCloneOriginVisualIds.add(String(reusableMedia.visualId));
                reusableMedia.clonedToVisualId = clonedVid;
                created = {
                  visualId: clonedVid,
                  sourceId: reusableMedia.sourceId,
                  audioOnly: reusableMedia.audioOnly,
                  effectiveType: Number(reusableMedia.effectiveType) || 4,
                  backend: reusableMedia.backend || 'ls_fav',
                  method: reusableMedia.method || 'media',
                  windowParam: null,
                  matchedLive: true,
                  appliedMonitorType: reusableMedia.appliedMonitorType,
                  sourceWidth:
                    Number(reusableMedia.sourceWidth) || Number(layer.sourceWidth) || width,
                  sourceHeight:
                    Number(reusableMedia.sourceHeight) || Number(layer.sourceHeight) || height,
                  uniAttr: cloneAttr,
                };
              }
            }
          }
          if (!created) {
            created = await createVisualForLayer(layer, width, height, fps, target ? { target } : liveSources);
          }
          if (created?.visualId && created.visualId !== '0') {
            const entry = {
              visualId: created.visualId,
              sourceId: created.sourceId,
              audioOnly: created.audioOnly,
              kind: normKind,
              effectiveType: created.effectiveType,
              backend: created.backend,
              monitorType: created.monitorType,
              appliedMonitorType: created.appliedMonitorType,
              method: created.method || normKind,
              windowParam: created.windowParam,
              matchedLive: created.matchedLive,
              clientCrop: null,
              lastCropFrameKey: '',
              // createVisualForLayer already passed a uniAttr carrying the
              // user's crop/resize to Create; GetVisualUniAttr echoes that
              // composed clip back. Marking it unapplied made refresh parse
              // the user crop as window insets after a scene switch, double-
              // cropping the layer (content back at pre-crop scale, clipped).
              customUniAttrApplied: Boolean(created.uniAttr),
              filterMap: new Map(),
              imageStat:
                created.backend === 'ls_image' && resolvedImagePath
                  ? nextImageStat || readImageFileStat(fs, resolvedImagePath)
                  : null,
              sourceWidth:
                Number(created.sourceWidth) ||
                Number(created.windowParam && created.windowParam.windowSize && created.windowParam.windowSize.x) ||
                Number(layer.sourceWidth) ||
                width,
              sourceHeight:
                Number(created.sourceHeight) ||
                Number(created.windowParam && created.windowParam.windowSize && created.windowParam.windowSize.y) ||
                Number(layer.sourceHeight) ||
                height,
              layer: { ...layer },
              signature: sig,
              // Real browser capture texture size (may be display-scaled
              // below the logical source size). Dropping it made every
              // later transform use the logical size as its denominator.
              captureWidth: Number(created.captureWidth) || 0,
              captureHeight: Number(created.captureHeight) || 0,
              captureZoom: Number(created.captureZoom) || 1,
              // Achromatic color-key layers render in a Chromium keying
              // window; transforms must describe that texture.
              colorKey: Boolean(created.colorKey),
            };
            state.visualLayerMap.set(clientId, entry);
            orderedVisualIds.push(created.visualId);
            newlyAddedVisuals.push({
              clientId,
              entry,
              visualId: created.visualId,
            });
          } else {
            throw new Error('MediaSDK did not create a usable visual.');
          }
        } catch (err) {
          if (
            normKind === 'browser' ||
            normKind === 'camera' ||
            sceneVisual.layerColorKeySpec(layer)
          ) {
            destroyBrowserSource(clientId);
          }
          sourceFailed(layer, err);
        }
      } else {
        existing.layer = { ...layer };
        syncBrowserCaptureScale(clientId, existing, layer);
        if (
          (existing.backend === 'ls_game_client_wgc' ||
            existing.backend === 'ls_window' ||
            existing.backend === 'ls_game') &&
          existing.matchedLive
        ) {
          if (target?.matchedLive) existing.windowParam = target.windowParam;
          await refreshVisualClientCrop(existing, { waitForFrameMs: 0 }).catch((err) =>
            warnScene('refreshVisualClientCrop', err, { visualId: existing.visualId })
          );
        }
        const uniAttr = buildVisualUniAttrForEntry(existing, layer, width, height, fps);
        orderedVisualIds.push(existing.visualId);
        await callMediaSdk('ls_visual.SetVisualUniAttr', {
          visualId: existing.visualId,
          visualUniAttr: uniAttr,
        })
          .then(() => {
            recordAppliedVisualUniAttr(existing, uniAttr);
          })
          .catch((err) =>
            warnScene('setVisualUniAttr', err, { layerId: clientId, visualId: existing.visualId })
          );
        await syncVisualFiltersForEntry(existing, layer.filters).catch((err) =>
          warnScene('syncVisualFilters', err, { layerId: clientId, visualId: existing.visualId })
        );
      }
    }

    if (state.activeCanvasId) {
      const layoutCanvasInfo = {
        sceneInfo: { layoutMode: state.activeLayoutMode, sceneId: state.activeSceneId },
        canvasId: state.activeCanvasId,
      };
      if (newlyAddedVisuals.length > 0) {
        const newlyAddedVisualIds = newlyAddedVisuals.map((item) => item.visualId);
        const failures = await visuals.attachVisuals(
          callMediaSdk, layoutCanvasInfo, state.usingLayoutScene, newlyAddedVisualIds
        );
        if (failures) {
          const rebuild = !rebuilt && !state.usingLayoutScene && !pendingSceneSwitchTransition &&
            !state.activeStreamId && !state.isStreaming && !state.activeRecordStreamId && !state.isRecording &&
            failures.size === orderedVisualIds.length && failures.size === newlyAddedVisuals.length &&
            [...failures.values()].every(e => !/timed out|dispatch failed|IPC disconnected/i.test(e.message));
          for (const { clientId, entry } of newlyAddedVisuals) {
            if (!failures.has(entry.visualId)) continue;
            if (!rebuild) sourceFailed(entry.layer, failures.get(entry.visualId));
            state.visualLayerMap.delete(clientId);
            state.visualRuntimeState.delete(entry.visualId);
            if (entry.kind === 'browser' || entry.kind === 'camera' || entry.colorKey) destroyBrowserSource(clientId);
          }
          await callMediaSdk('ls_visual.Remove', { visualIds: [...failures.keys()] })
            .catch(err => warnScene('removeUnattachedVisuals', err));
          if (rebuild) {
            await stSurfacePromise;
            await callMediaSdk('ls_canvas.DestoryCanvas', {canvasId: state.activeCanvasId});
            state.activeCanvasId = null;
            state.displayCanvasId = null;
            state.activeVisualIds = [];
            state.activeClientSceneId = '';
            return syncScene(params, true);
          }
          for (let i = orderedVisualIds.length - 1; i >= 0; --i) {
            if (failures.has(orderedVisualIds[i])) orderedVisualIds.splice(i, 1);
          }
        }

        // Wait briefly for newly added window/game sources to deliver their first frame and
        // native ApplyGameWindowClientClip insets BEFORE applying SetVisualUniAttr so we never
        // overwrite client-area clipping and can report exact client sourceWidth/sourceHeight.
        for (const added of newlyAddedVisuals) {
          if (failures?.has(added.visualId)) continue;
          const isWinOrGame =
            added.entry.backend === 'ls_game_client_wgc' ||
            added.entry.backend === 'ls_window' ||
            added.entry.backend === 'ls_game';
          if (isWinOrGame) {
            await refreshVisualClientCrop(added.entry, { waitForFrameMs: 420 }).catch((err) =>
              warnScene('refreshVisualClientCrop', err, { visualId: added.visualId })
            );
          }
          const finalUniAttr = buildVisualUniAttrForEntry(
            added.entry,
            added.entry.layer,
            width,
            height,
            fps
          );
          await callMediaSdk('ls_visual.SetVisualUniAttr', {
            visualId: added.visualId,
            visualUniAttr: finalUniAttr,
          })
            .then(() => {
              recordAppliedVisualUniAttr(added.entry, finalUniAttr);
            })
            .catch((err) =>
              warnScene('setVisualUniAttr', err, { layerId: added.clientId, visualId: added.visualId })
            );

          await syncVisualFiltersForEntry(added.entry, added.entry.layer.filters).catch((err) =>
            warnScene('syncVisualFilters', err, { layerId: added.clientId, visualId: added.visualId })
          );

          if ((added.entry.backend === 'ls_game' || added.entry.backend === 'ls_game_client_wgc') &&
              added.entry.matchedLive && added.entry.windowParam) {
            scheduleWindowFallback(added.clientId, added.visualId);
          }
        }
      }

      // Reconcile with the actual Program canvas before going live. A successful
      // local preview or a cached visual ID alone does not prove attachment.
      if ((params.prepareLive || pendingSceneSwitchTransition || (state.isStreaming && newlyAddedVisuals.length))
          && state.usingLayoutScene && orderedVisualIds.length) {
        const missing = await visuals.missingVisuals(callMediaSdk, layoutCanvasInfo, orderedVisualIds);
        if (missing?.length) {
          const errors = await visuals.attachVisuals(callMediaSdk, layoutCanvasInfo, true, missing);
          const stillMissing = await visuals.missingVisuals(callMediaSdk, layoutCanvasInfo, missing);
          const failed = stillMissing ?? [...(errors?.keys() ?? [])];
          if (failed.length) {
            const names = desiredLayers.filter(l => failed.includes(state.visualLayerMap.get(String(l.id))?.visualId))
              .map(l => l.name || l.kind);
            await discardIncomingScene();
            throw new Error('Missing from LIVE canvas: ' + names.join(', ') + '. Check Sources and retry.');
          }
          state.orderDirty = true;
        }
      }
      const orderChanged = orderedVisualIds.length !== state.activeVisualIds.length ||
        orderedVisualIds.some((id, i) => id !== state.activeVisualIds[i]);
      if ((orderChanged || params.prepareLive || state.orderDirty)
          && orderedVisualIds.length > 1 && state.usingLayoutScene) {
        try {
          const result = await callMediaSdk('ls_layout.ResetOrder', {
            canvasInfo: layoutCanvasInfo,
            visualIds: orderVisualIdsTopToBottom(orderedVisualIds),
          });
          if (result?.lessVisualIds?.length || result?.moreVisualIds?.length) {
            throw new Error('Program layer order does not match the scene.');
          }
          state.orderDirty = false;
        } catch (err) {
          state.orderDirty = true;
          warnScene('resetLayerOrder', err);
          if (params.prepareLive || pendingSceneSwitchTransition) {
            await discardIncomingScene();
            throw new Error('Cannot apply Program layer order: ' + err.message);
          }
        }
      }
    }

    await flushDeferredModeSwitch();

    if (params.prepareLive || pendingSceneSwitchTransition) {
      const missingOverlay = desiredLayers.find(l =>
        ['image', 'text', 'browser', 'alert_box', 'slideshow', 'color'].includes(l.kind)
        && sourceFailures.has(String(l.id)));
      if (missingOverlay) {
        await discardIncomingScene();
        throw sourceFailures.get(String(missingOverlay.id));
      }
    }
    if (desiredLayers.length && !orderedVisualIds.length &&
        (sourceFailures.size || pendingSceneSwitchTransition || params.prepareLive)) {
      state.activeVisualIds = [];
      await discardIncomingScene();
      if (sourceFailures.size) throw sourceFailures.values().next().value;
      if (waitingWindows.length) throw new Error(`Open ${waitingWindows[0].name} before switching scenes or going LIVE.`);
      throw new Error('No sources could be attached to the incoming scene.');
    }
    if (pendingSceneSwitchTransition) {
      const { newSceneId, layoutMode: switchMode, durMs, outgoing } = pendingSceneSwitchTransition;
      try {
        await callMediaSdk('ls_layout.SwitchScene', {
          sceneInfo: { layoutMode: switchMode, sceneId: newSceneId },
        });
      } catch (err) {
        // The current canvas is still on air. Never schedule it for deletion on failure.
        await discardIncomingScene();
        throw err;
      }
      // SwitchScene can assign a new preview ID even when the dimensions match.
      state.displayCanvasId = null;
      await applyLayoutCanvasViewport(width, height).catch((err) =>
        warnScene('applyLayoutCanvasViewport', err)
      );
      const oldCidKey = String(outgoing.canvasId || '');
      if (oldCidKey) {
        const timer = setTimeout(() => {
          cleanupDeferredTransitionScene(oldCidKey).catch(() => {
            // Best-effort cleanup of expired deferred transition scene.
          });
        }, durMs + 500);
        state.pendingTransitionCleanups.set(oldCidKey, { ...outgoing, timer });
      }
    }
    if (desiredClientSceneId) {
      state.activeClientSceneId = desiredClientSceneId;
    }

    state.activeVisualIds = orderedVisualIds;
    state.lastSceneSyncAt = Date.now();

    if (params.prepareLive) {
      // Start the frame deadline after the engine has finished activating the display.
      await stSurfacePromise;
      await ctx.captureGuard.beforeLive(desiredLayers, { waitingWindows, sourceFailures });
    }

    const syncedLayers = desiredLayers
      .map((layer) => {
        const clientId = String(layer.id);
        const entry = state.visualLayerMap.get(clientId);
        if (!entry) return null;
        return {
          id: clientId,
          sourceWidth: Math.round(
            Number(entry.sourceWidth) || Number(layer.sourceWidth) || width
          ),
          sourceHeight: Math.round(
            Number(entry.sourceHeight) || Number(layer.sourceHeight) || height
          ),
          method: String(entry.method || entry.backend || entry.kind || 'unknown'),
          // Preview must follow a reopened game without changing the saved scene.
          previewHwnd: entry.matchedLive && entry.windowParam?.hwnd
            ? String(entry.windowParam.hwnd)
            : undefined,
        };
      })
      .filter(Boolean);

    // 3. Synchronize Audio Mixer channels
    // Matching TikTok LIVE Studio 1.41.2 uot (Lve) & Ove: at most one primary microphone uses
    // Lyrax (isLyrax: true) and receives ANS/AGC options; speaker loopback and app audio use
    // non-Lyrax WASAPI/APP sources without ANS/AGC fields to prevent LyraxEngine errors.
    const desiredAudioIds = new Set(desiredAudios.map((a) => String(a.id)));

    for (const [clientAid, entry] of state.audioChannelMap.entries()) {
      if (!desiredAudioIds.has(clientAid)) {
        await capture.releaseCapture(callMediaSdk, state, entry);
        state.audioChannelMap.delete(clientAid);
      }
    }

    let fallbackMics = [];
    let fallbackSpeakers = [];
    if (needsDefaultMic && !(defInResp && defInResp.audioDevice && defInResp.audioDevice.id)) {
      const m = await callMediaSdk('ls_audio.EnumCaptureAudio', {}).catch(() => null);
      fallbackMics = (m && Array.isArray(m.audioDevices) && m.audioDevices) || [];
    }
    if (needsDefaultSpeaker && !(defOutResp && defOutResp.audioDevice && defOutResp.audioDevice.id)) {
      const s = await callMediaSdk('ls_audio.EnumRenderAudio', {}).catch(() => null);
      fallbackSpeakers = (s && Array.isArray(s.audioDevices) && s.audioDevices) || [];
    }

    const liveAudioDevices = {
      defaultInput: (defInResp && defInResp.audioDevice) || null,
      defaultOutput: (defOutResp && defOutResp.audioDevice) || null,
      microphones: fallbackMics,
      speakers: fallbackSpeakers,
    };
    const liveAppAudioList = filterEnumeratedAppAudios(
      (enumAppAudioResp && enumAppAudioResp.audioDevices) || []
    );

    const resolvedChannels = desiredAudios.map((ch) => {
      const clientAid = String(ch.id);
      const normKind = String(ch.kind || 'mic').trim().toLowerCase();
      if (normKind === 'app') {
        const res = resolveAppAudioTarget(ch, {
          appAudios: liveAppAudioList,
          windows: liveWindowList,
          games: liveGameList,
          isPidAlive: isProcessPidAlive,
        });
        return {
          ch,
          clientAid,
          normKind,
          resolved: res.resolved,
          usesDefault: false,
          deviceId: res.deviceId,
          device: res.device,
        };
      }
      // A transient default-device query failure is not a device change. Do
      // not switch to the first enumerated mic (or tear down a running one).
      const current = state.audioChannelMap.get(clientAid);
      const preferred = normKind === 'speaker' ? liveAudioDevices.defaultOutput : liveAudioDevices.defaultInput;
      if (current?.usesDefault && current.kind === normKind && !preferred?.id &&
          isDefaultAudioDeviceId(ch.device?.id)) {
        return { ch, clientAid, normKind, resolved: true, usesDefault: true,
          deviceId: current.deviceId, device: { id: current.deviceId } };
      }
      const res = resolveAudioDeviceForChannel(ch, liveAudioDevices);
      return {
        ch,
        clientAid,
        normKind,
        resolved: res.resolved,
        usesDefault: res.usesDefault,
        deviceId: res.deviceId,
        device: res.device,
      };
    });

    const channelNeedsLyraxDsp = (ch) => {
      if (!ch || ch.isLyrax === false) return false;
      const { ansOption, agcOption } = normalizeAudioOptions(ch.ansOption, ch.agcOption);
      const aecOption = normalizeAecOption(ch.aecOption);
      return ansOption !== 0 || agcOption !== 1 || aecOption !== 0;
    };

    let lyraxOwnerClientId = null;
    for (const item of resolvedChannels) {
      if (
        !item.resolved ||
        item.normKind === 'speaker' ||
        item.normKind === 'app' ||
        !channelNeedsLyraxDsp(item.ch)
      ) {
        continue;
      }
      const existing = state.audioChannelMap.get(item.clientAid);
      if (
        existing &&
        existing.requestedLyrax &&
        existing.deviceId === item.deviceId &&
        existing.kind === item.normKind
      ) {
        lyraxOwnerClientId = item.clientAid;
        break;
      }
    }
    if (!lyraxOwnerClientId) {
      for (const item of resolvedChannels) {
        if (
          !item.resolved ||
          item.normKind === 'speaker' ||
          item.normKind === 'app' ||
          !channelNeedsLyraxDsp(item.ch)
        ) {
          continue;
        }
        lyraxOwnerClientId = item.clientAid;
        break;
      }
    }

    for (const item of resolvedChannels) {
      const { ch, clientAid, normKind, resolved, usesDefault, deviceId } = item;
      const existing = state.audioChannelMap.get(clientAid);
      const wantLyrax = clientAid === lyraxOwnerClientId;
      if (existing && resolved && existing.deviceId === deviceId &&
          existing.kind === normKind && existing.requestedLyrax === wantLyrax) {
        existing.lastChannel = ch;
        existing.usesDefault = usesDefault;
        await capture.applyControls(callMediaSdk, existing).catch(err =>
          warnScene('setAudioUniAttr', err, { audioId: existing.audioId }));
        continue;
      }
      if (existing) {
        await capture.releaseCapture(callMediaSdk, state, existing);
        state.audioChannelMap.delete(clientAid);
      }
      if (!resolved) continue;
      try {
        const entry = await capture.openCapture(callMediaSdk, state, item, wantLyrax);
        state.audioChannelMap.set(clientAid, entry);
      } catch (err) {
        warnScene('startAudioCapture', err, { channelId: clientAid });
      }
    }

    state.activeAudioIds = Array.from(state.audioChannelMap.values()).map((v) => v.audioId);
    if (typeof ctx.reconcileVisualAudioMonitors === 'function') {
      await ctx.reconcileVisualAudioMonitors();
    }
    const surfaceReady = await stSurfacePromise;

    return {
      synced: true,
      canvasId: state.activeCanvasId,
      visualCount: state.activeVisualIds.length,
      audioCount: state.activeAudioIds.length,
      layers: syncedLayers,
      waitingWindows,
      previewSurface: surfaceReady && state.stTextureHandle ? {
        pid: Number(state.mediaServerPid),
        handle: state.stTextureHandle,
        serial: state.stTextureSeq,
      } : undefined,
      bridgePid: process.pid,
      mediaServerPid: state.mediaServerPid,
    };
    } finally {
      await flushDeferredModeSwitch();
    }
  },

  // Fast single-layer transform update for smooth OBS canvas drag/resize
  'mediasdk.updateLayerTransform': async (params) => {
    const clientId = String(params.id || '');
    const entry = state.visualLayerMap.get(clientId);
    if (!entry || !state.mediaSdkReady) {
      return { updated: false };
    }
    const nextLayer = params.layer || {};
    entry.layer = { ...(entry.layer || {}), ...nextLayer };
    syncBrowserCaptureScale(clientId, entry, entry.layer);
    const uniAttr = buildVisualUniAttrForEntry(
      entry,
      entry.layer,
      state.canvasWidth,
      state.canvasHeight,
      state.canvasFps
    );
    await callMediaSdk('ls_visual.SetVisualUniAttr', {
      visualId: entry.visualId,
      visualUniAttr: uniAttr,
    });
    recordAppliedVisualUniAttr(entry, uniAttr);
    return { updated: true, visualId: entry.visualId };
  },

  'mediasdk.refreshBrowserSource': async (params = {}) => {
    const clientId = String(params.clientId || '').trim();
    const rec = state.browserWindows.get(clientId);
    if (!rec || !rec.win || rec.win.isDestroyed()) {
      return { refreshed: false };
    }
    sendEvent('browser.status', { layerId: clientId, state: 'loading' });
    rec.win.webContents.reloadIgnoringCache();
    return { refreshed: true };
  },

  'mediasdk.setImageFile': async (params = {}) => {
    const clientId = String(params.clientId || params.id || '').trim();
    const filePath = String(params.path || '').trim();
    const entry = state.visualLayerMap.get(clientId);
    if (!entry || !entry.visualId || !state.mediaSdkReady || !filePath) {
      return { updated: false };
    }
    if (!fs.existsSync(filePath)) {
      return { updated: false, error: 'file not found' };
    }
    if (entry.backend !== 'ls_image' || entry.kind === 'browser') return { updated: false };
    await visuals.replaceImageSource(callMediaSdk, entry, filePath);
    entry.imageStat = readImageFileStat(fs, filePath);
    if (entry.layer) {
      entry.layer.imagePath = filePath;
      if (entry.kind === 'alert_box') {
        entry.layer.sourceKey = filePath;
        entry.layer.payload = { ...(entry.layer.payload || {}), path: filePath };
      }
      entry.signature = buildSceneLayerSignature(entry.layer);
    }
    return { updated: true, visualId: entry.visualId };
  },

  'mediasdk.applySceneTransition': async (params = {}) => {
    state.activeTransitionConfig = { ...params };
    if (!state.mediaSdkReady || !state.activeCanvasId) {
      return { applied: true, pending: true };
    }
    try {
      const filterId = await ensureCanvasTransitionFilter(params, [state.activeCanvasId]);
      if (!filterId) {
        return { applied: true, kind: 'cut' };
      }
      return { applied: true, filterId };
    } catch (err) {
      warnScene('applySceneTransition', err);
      return { applied: false, error: String(err) };
    }
  },

  // Capture real composited canvas frame for OBS Display Stage preview
  'mediasdk.capturePreviewFrame': async (params = {}) => {
    if (!state.mediaSdkReady || !state.activeCanvasId) {
      return { ok: false, reason: 'no_canvas' };
    }
    state.previewEnabled = true;

    const previewPath = path.join(userDataDir, 'obs_preview_frame.jpg');
    const maxW = Math.max(64, Number(params.maxWidth) || 1920);
    const maxH = Math.max(64, Number(params.maxHeight) || 1080);
    const jpegQuality = Math.max(1, Math.min(100, Math.round(Number(params.jpegQuality) || 80)));

    const canvasW = Math.max(1, Number(state.canvasWidth) || 1920);
    const canvasH = Math.max(1, Number(state.canvasHeight) || 1080);
    const fitScale = Math.min(1, maxW / canvasW, maxH / canvasH);
    const outW = Math.max(16, Math.round(canvasW * fitScale));
    const outH = Math.max(16, Math.round(canvasH * fitScale));

    const snapKey = `${state.activeCanvasId}:${outW}x${outH}q${jpegQuality}`;
    const nowMs = Date.now();
    if (
      previewSnapCache &&
      previewSnapCache.key === snapKey &&
      nowMs - previewSnapCache.at < 90
    ) {
      return previewSnapCache.result;
    }
    if (previewSnapInFlight && previewSnapInFlight.key === snapKey) {
      return previewSnapInFlight.promise;
    }
    if (nowMs < previewSnapRetryAt) {
      return {
        ok: false,
        reason: 'snapshot_backoff',
        retryAfterMs: previewSnapRetryAt - nowMs,
      };
    }
    const snapPromise = (async () => {
      const snap = await takeMediaSdkSnapshot({
        targetType: 2, // TARGET_CANVAS
        targetId: String(state.activeCanvasId),
        outputFilePath: previewPath,
        format: 1, // IMAGE_FORMAT_JPEG
        outputWidth: outW,
        outputHeight: outH,
        jpegQuality,
        timeoutMs: 1800,
      });
      if (snap && snap.ok) {
        previewSnapFailStreak = 0;
        previewSnapRetryAt = 0;
        const result = {
          ok: true,
          path: snap.path,
          width: snap.width || outW,
          height: snap.height || outH,
          method: snap.method,
        };
        previewSnapCache = { key: snapKey, at: Date.now(), result };
        return result;
      }
      previewSnapFailStreak += 1;
      previewSnapRetryAt =
        Date.now() + Math.min(4000, 250 * 2 ** (previewSnapFailStreak - 1));
      return { ok: false, reason: (snap && snap.reason) || 'snapshot_unavailable' };
    })();
    previewSnapInFlight = { key: snapKey, promise: snapPromise };
    try {
      return await snapPromise;
    } finally {
      if (previewSnapInFlight && previewSnapInFlight.promise === snapPromise) {
        previewSnapInFlight = null;
      }
    }
  },

  // Verify that MediaSDK_Server.exe compositor renders real non-black pixels on the active canvas
  'mediasdk.verifyCanvasPixels': async (params = {}) => {
    if (!state.mediaSdkReady || !state.activeCanvasId) {
      return {
        ok: false,
        width: 0,
        height: 0,
        nonBlackRatio: 0,
        meanLuma: 0,
        method: 'no_canvas',
      };
    }

    const settleMs = Math.max(400, Math.min(2000, Number(params.settleMs) || 550));
    await waitForActiveVisualTextures(settleMs, settleMs + 450);

    const snapPath = path.join(userDataDir, 'canvas_verify_snapshot.png');
    const outW = Math.max(16, Number(state.canvasWidth) || 1920);
    const outH = Math.max(16, Number(state.canvasHeight) || 1080);

    let lastResult = {
      ok: false,
      width: 0,
      height: 0,
      nonBlackRatio: 0,
      meanLuma: 0,
      method: 'snapshot_unavailable',
    };

    for (let attempt = 0; attempt < 2; attempt++) {
      const snap = await takeMediaSdkSnapshot({
        targetType: 2, // TARGET_CANVAS
        targetId: String(state.activeCanvasId),
        outputFilePath: snapPath,
        format: 2, // IMAGE_FORMAT_PNG
        outputWidth: outW,
        outputHeight: outH,
        jpegQuality: 95,
        timeoutMs: 2800,
      });

      if (snap && snap.ok && fs.existsSync(snap.path)) {
        const img = electron.nativeImage.createFromPath(snap.path);
        const size = img.getSize();
        const bmp = img.toBitmap();
        const stats = analyzeBitmapPixels(bmp, size.width, size.height);
        lastResult = {
          ok: stats.ok,
          width: stats.width,
          height: stats.height,
          nonBlackRatio: stats.nonBlackRatio,
          meanLuma: stats.meanLuma,
          method: snap.method,
        };
        if (lastResult.ok) {
          return lastResult;
        }
      }

      if (attempt === 0) {
        await fallbackStuckGameVisualsToWindowWgc();
        await new Promise((r) => setTimeout(r, 500));
      }
    }

    return lastResult;
  },

  'mediasdk.setEditorSampling': async ({ interval, seq }) => {
    // Focus changes may arrive out of order from separate UI tasks.
    if (Number.isSafeInteger(seq) && seq > (state.editorSampleSeq || 0)
        && [0, 250, 500, 1000].includes(interval)) {
      state.editorSampleSeq = seq;
      state.editorSampleMs = interval;
      for (const rec of state.browserWindows.values()) rec.updateSampling?.();
    }
    return { interval: state.editorSampleMs ?? 250 };
  },

  'mediasdk.setPreviewEnabled': async (params) => {
    state.previewEnabled = Boolean(params.enabled);
    // The encoder shares the SDK render clock. Hiding the editor must never
    // stop that clock or re-enable it unnecessarily.
    if (state.mediaSdkReady && state.previewEnabled) {
      await ensureHeadlessSharedTextureSurface(state.canvasWidth, state.canvasHeight).catch((err) =>
        warnScene('setPreviewEnabled', err)
      );
    }
    return { previewEnabled: state.previewEnabled };
  },

  // Backward-compatible single-source configureScene
  'mediasdk.configureScene': async (params) => {
    const width = Number(params.width) || 1920;
    const height = Number(params.height) || 1080;
    const fps = Number(params.fps) || 60;
    const layers = [];
    if (params.sourcePayload) {
      layers.push({
        id: 'legacy_layer_1',
        kind: params.sourceKind || 'monitor',
        payload: params.sourcePayload,
        x: 0,
        y: 0,
        width,
        height,
        sourceWidth: width,
        sourceHeight: height,
        visible: true,
      });
    }
    const audioChannels = [];
    if (params.micDevice) {
      audioChannels.push({
        id: 'legacy_mic',
        kind: 'mic',
        device: params.micDevice,
        volume: 1.0,
        muted: false,
      });
    }
    if (params.speakerDevice) {
      audioChannels.push({
        id: 'legacy_spk',
        kind: 'speaker',
        device: params.speakerDevice,
        volume: 1.0,
        muted: false,
      });
    }
    return ctx.getRpcHandlers()['mediasdk.syncObsScene']({
      width,
      height,
      fps,
      previewEnabled: Boolean(params.previewEnabled),
      layers,
      audioChannels,
    });
  },

  };
};
