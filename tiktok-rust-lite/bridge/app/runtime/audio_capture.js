'use strict';

const {
  buildAudioSettingParam,
  buildNativeAudioFilterPlan,
} = require('../protocol/stream_audio.js');

async function detachSingleFilter(callMediaSdk, audioId, filterId) {
  if (!filterId) return;
  await callMediaSdk('ls_audio.RemoveFilter', {
    audioId,
    filterId,
  }).catch(() => {});
  await callMediaSdk('ls_audiofilter.Remove', { filterId }).catch(() => {});
}

async function detachAllAudioFilters(callMediaSdk, entry) {
  const chain = Array.isArray(entry.filterChain) ? entry.filterChain : [];
  while (chain.length > 0) {
    const item = chain.pop();
    if (item && item.mediaFilterId) {
      await detachSingleFilter(callMediaSdk, entry.audioId, item.mediaFilterId);
    }
  }
  entry.speexFilterId = '';
  entry.appliedSpeexDb = 0;
}

function syncLegacySpeexBookkeeping(entry) {
  const speex = Array.isArray(entry.filterChain)
    ? entry.filterChain.find((item) => item && item.filterType === 1)
    : null;
  if (!speex) {
    entry.speexFilterId = '';
    entry.appliedSpeexDb = 0;
    return;
  }
  entry.speexFilterId = speex.mediaFilterId;
  try {
    const parsed = JSON.parse(speex.payloadJson);
    entry.appliedSpeexDb =
      parsed && parsed.enable && parsed.speexNoiseSuppressFilter
        ? Number(parsed.speexNoiseSuppressFilter.suppressLevel) || 0
        : 0;
  } catch {
    entry.appliedSpeexDb = 0;
  }
}

async function reconcileAudioFilterChain(callMediaSdk, entry, desiredFilters) {
  const chain = (entry.filterChain ??= []);
  const desired = Array.isArray(desiredFilters) ? desiredFilters : [];

  let commonLen = 0;
  const minLen = Math.min(chain.length, desired.length);
  while (
    commonLen < minLen &&
    chain[commonLen].clientFilterId === desired[commonLen].clientFilterId &&
    chain[commonLen].filterType === desired[commonLen].filterType &&
    chain[commonLen].processorKey === desired[commonLen].processorKey
  ) {
    commonLen += 1;
  }

  // 1. Glitch-free 0 ms in-place parameter & enable updates on matching stack prefix.
  for (let i = 0; i < commonLen; i += 1) {
    if (entry._released) return;
    const active = chain[i];
    const target = desired[i];
    if (active.payloadJson !== target.payloadJson) {
      await callMediaSdk('ls_audiofilter.SetAudioFilter', {
        filterId: active.mediaFilterId,
        audioFilter: target.updateAudioFilter,
      })
        .then(() => {
          active.payloadJson = target.payloadJson;
        })
        .catch(() => {});
    }
  }

  // 2. Detach & remove diverged suffix in reverse stack order.
  while (chain.length > commonLen) {
    const removed = chain.pop();
    if (removed && removed.mediaFilterId) {
      await detachSingleFilter(callMediaSdk, entry.audioId, removed.mediaFilterId);
    }
  }

  // 3. Create & attach new filters in exact top-to-bottom stack order.
  for (let i = commonLen; i < desired.length; i += 1) {
    if (entry._released) return;
    const target = desired[i];
    let createdId = '';
    try {
      const created = await callMediaSdk('ls_audiofilter.Create', {
        filterType: target.filterType,
        audioFilter: target.createAudioFilter,
      });
      createdId = created && created.filterId ? String(created.filterId) : '';
      if (!createdId || createdId === '0') continue;
      if (entry._released) {
        await callMediaSdk('ls_audiofilter.Remove', { filterId: createdId }).catch(() => {});
        return;
      }
      await callMediaSdk('ls_audio.AddFilter', {
        audioId: entry.audioId,
        filterId: createdId,
      });
      chain.push({
        clientFilterId: target.clientFilterId,
        kind: target.kind,
        filterType: target.filterType,
        processorKey: target.processorKey,
        mediaFilterId: createdId,
        payloadJson: target.payloadJson,
      });
    } catch {
      if (createdId && createdId !== '0') {
        await callMediaSdk('ls_audiofilter.Remove', { filterId: createdId }).catch(() => {});
      }
      // Keep raw audio capture alive even if an individual filter plugin rejects an exotic format.
    }
  }
}

// Reapplying syncOffset, monitor routing or DSP during a visual change or
// fader drag can interrupt capture. The SDK accepts partial optional fields.
async function applyControlsOnce(callMediaSdk, entry) {
  if (entry._released) return;
  const ch = entry.lastChannel || {};
  const settings = buildAudioSettingParam(ch);
  const plan = buildNativeAudioFilterPlan(ch, {
    kind: entry.kind,
    isLyrax: entry.isLyrax,
    mdspGraphDir: entry.mdspGraphDir,
  });

  const previous = entry.appliedAudio;
  const delta = {};
  let changes;
  for (const key in settings) {
    if (settings[key] !== previous?.settingParam[key]) {
      (changes ??= {})[key] = settings[key];
    }
  }
  if (changes) delta.settingParam = changes;
  const next = { settingParam: settings };
  if (entry.isLyrax) {
    const options = plan.lyraxOptions;
    for (const key in options) {
      next[key] = options[key];
      if (options[key] !== previous?.[key]) delta[key] = options[key];
    }
  }
  if (changes || delta.ansOption != null || delta.agcOption != null || delta.aecOption != null) {
    await callMediaSdk('ls_audio.SetAudioUniAttr', { audioId: entry.audioId, audioUniAttr: delta });
    entry.appliedAudio = next;
  }
  await reconcileAudioFilterChain(callMediaSdk, entry, plan.nativeFilters);
  syncLegacySpeexBookkeeping(entry);
}

function applyControls(callMediaSdk, entry) {
  const prev = entry._controlQueue || Promise.resolve();
  const run = prev.catch(() => {}).then(() => applyControlsOnce(callMediaSdk, entry));
  entry._controlQueue = run.catch(() => {});
  return run;
}

async function releaseCapture(callMediaSdk, state, entry) {
  entry._released = true;
  if (entry._controlQueue) {
    await entry._controlQueue;
  }
  const audioId = entry.audioId;
  await detachAllAudioFilters(callMediaSdk, entry);
  // Verified against ls_audio.StopAudioCapture.Request in mediasdk_proto.json: field 1 is audioCaptureId.
  if (entry.audioCaptureId) {
    await callMediaSdk('ls_audio.StopAudioCapture', {
      audioCaptureId: entry.audioCaptureId,
    }).catch(() => {});
  }
  await callMediaSdk('ls_audio.RemoveAudio', { audioId }).catch(() => {});
  state.rawAudioPeaks.delete(audioId);
}

async function openCapture(callMediaSdk, state, item, wantLyrax) {
  const { ch, normKind: kind, deviceId, device, usesDefault } = item;
  const app = kind === 'app';
  const audioUniAttr = {
    type: app ? 2 : 1, audioTrack: 1, device,
    settingParam: buildAudioSettingParam(ch), captureParam: {},
  };
  const mdspGraphDir = state && state.mdspGraphDir ? String(state.mdspGraphDir) : '';
  const create = async (isLyrax) => {
    const { audioId } = app
      ? await callMediaSdk('ls_audio.CreateAPPAudio', { audioUniAttr, excludePid: false })
      : await callMediaSdk('ls_audio.CreateWASAudio', {
          audioUniAttr, audioInputType: kind === 'speaker' ? 2 : 1, isLyrax,
        });
    if (!audioId || audioId === '0') throw new Error('Audio device could not be opened.');
    const entry = {
      audioId, audioCaptureId: '', kind, deviceId, usesDefault,
      isLyrax, requestedLyrax: wantLyrax, lastChannel: ch,
      speexFilterId: '', appliedSpeexDb: 0,
      filterChain: [], mdspGraphDir, _released: false, _controlQueue: null,
    };
    try {
      const capResp = await callMediaSdk('ls_audio.StartAudioCapture', { audioId });
      if (capResp && capResp.audioCaptureId) {
        entry.audioCaptureId = String(capResp.audioCaptureId);
      }
      await applyControls(callMediaSdk, entry);
      return entry;
    } catch (err) {
      await releaseCapture(callMediaSdk, state, entry);
      throw err;
    }
  };
  try {
    return await create(wantLyrax);
  } catch (err) {
    if (!wantLyrax || !state.mediaSdkReady || state.shuttingDown) throw err;
    // Keep a working WASAPI fallback until the user changes device or DSP mode.
    return create(false);
  }
}

module.exports = { applyControls, openCapture, releaseCapture, reconcileAudioFilterChain };
