'use strict';

// 1.41.2 acknowledges ls_image.SetFile even when MediaSourceResetFile failed.
// Swap the source, not the layer: keep its canvas order, transform and filters intact.
// The caller serializes this with scene changes and other writes to the same layer.
async function replaceImageSource(callMediaSdk, target, path) {
  const previous = target.sourceId;
  const { sourceId } = await callMediaSdk('ls_source.CreateSource', {
    sourceType: 5, // SOURCE_TYPE_IMAGE
    sourceInfo: { imageInfo: { materialParam: { path, loop: true } } },
  });
  if (!sourceId || sourceId === '0') throw new Error('MediaSDK could not open the overlay image.');
  try {
    await callMediaSdk('ls_layer.UpdateLayerSource', {
      layerId: target.visualId, targetSourceId: sourceId,
    });
  } catch (err) {
    // DestorySource is the actual spelling in the SDK schema.
    await callMediaSdk('ls_source.DestorySource', { sourceIds: [sourceId] }).catch(() => {});
    throw err;
  }
  target.sourceId = sourceId;
  if (previous && previous !== '0' && previous !== sourceId) {
    await callMediaSdk('ls_source.DestorySource', { sourceIds: [previous] });
  }
}

// AddVisuals can partially succeed. Never re-add an attached ID or tear down
// successful siblings because another source was rejected.
async function missingVisuals(callMediaSdk, canvasInfo, ids) {
  const reply = await callMediaSdk('ls_layout.EnumVisuals', { canvasInfo }, 1500).catch(() => null);
  if (!Array.isArray(reply?.visualInfos)) return null;
  const found = new Set(reply.visualInfos.map(v => String(v.visualId)));
  return ids.filter(id => !found.has(String(id)));
}

// Keep layout visuals on the layout API. A raw AddLayers call cannot confirm
// membership in the scene selected for the encoder.
async function attachVisuals(callMediaSdk, canvasInfo, usingLayoutScene, visualIds) {
  const ids = [...new Set(visualIds)];
  if (!ids.length) return null;
  const transient = err => ['timed out', 'dispatch failed', 'ipc disconnected']
    .some(text => String(err.message).toLowerCase().includes(text));
  const wait = () => new Promise(resolve => setTimeout(resolve, 250));
  let pending = ids;
  const failures = new Map();
  if (usingLayoutScene) {
    const add = async group => {
      const result = await callMediaSdk('ls_layout.AddVisuals', { canvasInfo, visualIds: group });
      const failed = new Set((result.failedVisualIds || []).map(String));
      return group.filter(id => failed.has(String(id)));
    };
    try {
      pending = await add(ids);
    } catch (err) {
      const absent = await missingVisuals(callMediaSdk, canvasInfo, ids);
      if (transient(err)) {
        const unknown = absent ?? ids;
        return unknown.length ? new Map(unknown.map(id => [id, err])) : null;
      }
      pending = absent ?? ids;
    }
    if (!pending.length) return null;
    // One grace period for the entire batch. Avoid N separate delays for N overlays.
    await wait();
    pending = await missingVisuals(callMediaSdk, canvasInfo, pending) ?? pending;
    for (const id of pending) {
      try {
        if ((await add([id])).length) failures.set(id, new Error('Program rejected the source. Check its file or device.'));
      } catch (err) {
        failures.set(id, err);
      }
    }
    if (failures.size) {
      const absent = await missingVisuals(callMediaSdk, canvasInfo, [...failures.keys()]);
      if (absent) {
        const missing = new Set(absent);
        for (const id of failures.keys()) if (!missing.has(id)) failures.delete(id);
      }
    }
  } else {
    // Standalone canvas fallback has no layout scene. Only retry definitive failures.
    const retry = [];
    const add = id => callMediaSdk('ls_canvas.AddLayers', { canvasId: canvasInfo.canvasId, layerIds: [id] });
    for (const id of ids) {
      try { await add(id); }
      catch (err) {
        if (transient(err)) failures.set(id, err);
        else retry.push(id);
      }
    }
    if (retry.length) await wait();
    for (const id of retry) {
      try { await add(id); } catch (err) { failures.set(id, err); }
    }
  }
  return failures.size ? failures : null;
}

// TikTok LIVE Studio 1.41.2: main-bundle.js IsInstallBonjour and
// 50362.1e1a3cba.js BytelinkVisual. The SDK can provide its own mDNS responder.
async function checkBonjour(callMediaSdk) {
  const result = await callMediaSdk('ls_bytelink.BonjourCheck', {}, 2500);
  return Boolean(result.bonjourCheck);
}

async function createMobileCast(callMediaSdk, visualUniAttr, payload = {}, lastDestroyAt = 0) {
  const protocol = Number(payload.protocol ?? 1);
  if (!Number.isInteger(protocol) || protocol < 0 || protocol > 3) {
    throw new Error('Select an iOS or Android screen casting mode in Properties.');
  }
  if (protocol === 1 && !await checkBonjour(callMediaSdk)) {
    throw new Error('AirPlay requires Bonjour. Open Mobile Cast Properties for the Apple download, then restart TikTok Rust Lite.');
  }
  // When a wired USB CastMate receiver (protocol 2 or 3) was just stopped, wait ~950ms for iOS/Android
  // USB MuxConfiguration restore (5 -> 4) to settle before opening a new session; starting sooner
  // triggers qcast Fast_PlugIn_And_Fast_StopService (13030052) or Protocol_TimeOut (13030018).
  if ((protocol === 2 || protocol === 3) && Number(lastDestroyAt) > 0) {
    const elapsed = Date.now() - Number(lastDestroyAt);
    if (elapsed >= 0 && elapsed < 950) {
      await new Promise((resolve) => setTimeout(resolve, 950 - elapsed));
    }
  }
  // Use the official empty bytecast_config default, not forced server/USB flags.
  const optionConfigs = [{ castmateOptionType: 15, optionConfig: '{}' }];
  if (protocol === 2) {
    optionConfigs.push({
      castmateOptionType: 2,
      optionConfig: JSON.stringify({ set_audio_source: 3, mic_scale: payload.openMic ? payload.micScale ?? 0 : 0 }),
    });
  }
  const volume = Number(payload.volume);
  const mtRaw = Number(payload.monitorType);
  // Default to AUDIO_MONITOR_ALL (3 = Stream + PC): iOS/Android screen casting routes phone
  // speaker audio into PC, so muting local monitor by default leaves the user with no sound.
  // Users can pick a dedicated Monitoring Device (e.g. physical headphones instead of Voicemeeter)
  // or switch between Stream+PC / PC Only / Stream Only in Audio Mixer or Properties.
  const monitorType = Number.isInteger(mtRaw) && mtRaw >= 1 && mtRaw <= 3 ? mtRaw : 3;
  return callMediaSdk('ls_bytelink.Create', {
    visualUniAttr,
    createParam: {
      castmateProtocolType: protocol,
      name: String(payload.castName || '').trim() || (protocol % 2 ? 'TTLiveStudioIOS' : 'TTLiveStudioAndroid'),
      format: 3, // PIXEL_FORMAT_NV12
      bufferType: 1, // AV_BUFFER_MEMORY
      latency: 100,
      colorConfig: { colorSpace: 1, colorRange: 1 }, // COLOR_SPACE_BT709 (1), VIDEO_RANGE_PARTIAL (1)
      optionConfigs,
      audioTrack: 1,
      audioSetting: {
        volume: Number.isFinite(volume) ? Math.max(0, Math.min(2, volume)) : 1,
        mute: Boolean(payload.muted),
        syncOffset: 0,
        downMixMono: false,
        balanceing: 0.5,
        monitorType,
      },
    },
  });
}

module.exports = { missingVisuals, attachVisuals, replaceImageSource, checkBonjour, createMobileCast };
