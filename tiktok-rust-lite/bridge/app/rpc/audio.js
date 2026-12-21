'use strict';

const capture = require('../runtime/audio_capture.js');
const streamAudio = require('../protocol/stream_audio.js');
const ipcBrowser = require('../protocol/ipc_browser.js');

module.exports = function createAudioRpcHandlers(ctx) {
  const { callMediaSdk, state, resolveAndSyncMonitorDevice, reconcileVisualAudioMonitors } = ctx;

  return {
  'mediasdk.setMonitorDevice': async (params = {}) => {
    const rawId = String(params.deviceId || '').trim();
    if (typeof resolveAndSyncMonitorDevice === 'function') {
      const appliedId = await resolveAndSyncMonitorDevice(rawId, { force: true });
      return { updated: Boolean(appliedId), deviceId: appliedId || '' };
    }
    return { updated: false, deviceId: '' };
  },

  'mediasdk.setVisualAudio': async (params = {}) => {
    const clientId = String(params.clientId || '').trim();
    const entry = state.visualLayerMap.get(clientId);
    if (!entry || (!entry.sourceId && !entry.visualId)) {
      return { updated: false };
    }
    const volRaw = Number(params.volume);
    const volume = Number.isFinite(volRaw) ? Math.max(0, Math.min(2, volRaw)) : 1.0;
    const mute = Boolean(params.muted);
    const defaultMonitor = entry.kind === 'mobile_cast' ? 3 : 1;
    const monitorType = streamAudio.normalizeAudioMonitorType(
      params.monitorType !== undefined ? params.monitorType : defaultMonitor
    );
    if (entry.layer) {
      if (!entry.layer.payload || typeof entry.layer.payload !== 'object') {
        entry.layer.payload = {};
      }
      entry.layer.payload.volume = volume;
      entry.layer.payload.muted = mute;
      entry.layer.payload.monitorType = monitorType;
      if (entry.layer.kind === 'media') {
        entry.layer.mediaVolume = volume;
        entry.layer.mediaMuted = mute;
      }
      entry.signature = ipcBrowser.buildSceneLayerSignature(entry.layer);
    }
    // Verified against ls_audio.AudioUniAttr in mediasdk_proto.json:
    // field 2 = audioTrack, field 4 = settingParam. Omit audioSubtrack to avoid Track 201 duplication.
    const effectiveMonitorType = streamAudio.resolveEffectiveVisualMonitorType(
      monitorType,
      state.lastRenderDeviceId || state.preferredRenderDeviceId || '',
      state.audioChannelMap ? state.audioChannelMap.values() : []
    );
    entry.appliedMonitorType = effectiveMonitorType;
    const audioUniAttr = {
      audioTrack: 1,
      settingParam: streamAudio.buildAudioSettingParam({
        volume,
        muted: mute,
        syncOffsetMs: 0,
        mono: Boolean(params.mono),
        balance: Number.isFinite(Number(params.balance)) ? Number(params.balance) : 0,
        monitorType: effectiveMonitorType,
      }),
    };
    const audioId = entry.sourceId || entry.visualId;
    await callMediaSdk('ls_audio.SetAudioUniAttr', {
      audioId,
      audioUniAttr,
    }).catch(async () => {
      if (entry.visualId && entry.visualId !== audioId) {
        await callMediaSdk('ls_audio.SetAudioUniAttr', {
          audioId: entry.visualId,
          audioUniAttr,
        });
      }
    });
    return { updated: true, audioId };
  },

  // Fast single audio fader / mute / ANS / AEC / balance / monitor update for OBS Audio Mixer
  'mediasdk.updateAudioChannel': async (params) => {
    const clientAid = String(params.id || '');
    const entry = state.audioChannelMap.get(clientAid);
    if (!entry || !state.mediaSdkReady) {
      return { updated: false };
    }
    // The fast mixer RPC omits device selection. Keep the user's latest settings
    // even if this device just disappeared and the SDK rejects the update.
    const target = (entry.lastChannel ??= {});
    if (params && typeof params === 'object') {
      for (const [k, v] of Object.entries(params)) {
        if (v !== undefined) {
          target[k] = v;
        }
      }
    }
    await capture.applyControls(callMediaSdk, entry);
    if (typeof reconcileVisualAudioMonitors === 'function') {
      await reconcileVisualAudioMonitors();
    }
    return { updated: true, audioId: entry.audioId };
  },

  // Poll real-time dB-normalized audio VU meter levels per client channel
  'mediasdk.getAudioPeaks': async () => {
    const now = Date.now();
    const peaks = {};
    for (const [clientAid, entry] of state.audioChannelMap.entries()) {
      const p = state.rawAudioPeaks.get(entry.audioId);
      if (p && now - p.updatedAt < 1200) {
        peaks[clientAid] = [p.left, p.right];
      } else {
        peaks[clientAid] = [0, 0];
      }
    }
    return { peaks };
  },

  };
};
