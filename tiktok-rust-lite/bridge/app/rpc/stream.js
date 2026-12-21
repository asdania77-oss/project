'use strict';

const capture = require('../runtime/capture_guard.js');
const boostFeed = require('../protocol/boost_feed.js');
const streamAudio = require('../protocol/stream_audio.js');

const DEVICE_INFO_CACHE_TTL_MS = 5000;

function createStreamRpcHandlers(ctx) {
  const {
    TIKTOK_STUDIO_AID,
    app,
    buildCreateRoomTopicParams,
    buildRecordStreamConfig,
    callMediaSdk,
    checkAllDynamicVisualsForSizeChanges,
    ensureCanvasReady,
    ensureHeadlessSharedTextureSurface,
    enumerateMediaEncoders,
    fs,
    gracefulShutdown,
    https,
    initMediaSdk,
    liveIm,
    normalizeStartStreamConfig,
    os,
    parseGameTagsResponse,
    path,
    pushLiveStudioSei,
    resolveAudioEncoder,
    resolveVideoEncoder,
    state,
    streamEventListeners,
    syncSessionCookiesAcrossDomains,
    ttFetchJson,
    waitForActiveVisualTextures,
  } = ctx;

  // The room exists before StartStream confirms video and survives RTMP resyncs.
  // Keep its owner here so a lost parent or SDK can still finish it.
  let creatingRoom = null;
  let activeRoom = null;
  let finishingRoom = null;
  ctx.currentLiveRoom = () => finishingRoom ? null : activeRoom;
  const readPerfClockMs = typeof ctx.now === 'function' ? ctx.now : Date.now;
  const highlight = require('../runtime/highlight.js').highlights(ctx, readPerfClockMs);
  let fragmentAllowed = false;
  let cachedSdkDeviceInfo = null;
  let cachedSdkDeviceInfoAt = 0;
  let cachedSdkDeviceInfoPid = null;
  let inflightSdkDeviceInfo = null;

  function trackRoomCreation(create) {
    return async params => {
      if (creatingRoom || finishingRoom || state.shuttingDown || !state.mediaSdkReady) {
        throw new Error('The streaming engine is not ready to create a room.');
      }
      if (activeRoom) {
        throw new Error('The previous LIVE room has not been closed.');
      }
      fragmentAllowed = false;
      creatingRoom = create(params);
      try {
        const response = await creatingRoom;
        if (response?.status_code === 0) {
          const id = String(response.data?.id_str || '').trim();
          if (!id) throw new Error('TikTok did not return a LIVE room ID.');
          activeRoom = { id, allowHighlight: fragmentAllowed, host: state.webcastBaseUrl };
        }
        return response;
      } finally {
        creatingRoom = null;
      }
    };
  }

  async function finishRoom({ roomId } = {}) {
    if (creatingRoom) await creatingRoom;
    if (activeRoom && roomId && String(roomId) !== activeRoom.id) {
      throw new Error('LIVE room ID changed.');
    }
    if (finishingRoom) return finishingRoom;
    highlight.clear();
    liveIm.stop();
    if (!activeRoom) return { skipped: true };
    const form = new URLSearchParams({ room_id: activeRoom.id, status: '4' });
    finishingRoom = ttFetchJson(`${activeRoom.host}/webcast/room/ping/anchor/`, {
      method: 'POST',
      timeoutMs: 5000,
      headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
      body: form.toString(),
    }).then(response => {
      if (response?.status_code !== 0) {
        throw new Error('TikTok did not confirm the end of the LIVE room.');
      }
      activeRoom = null;
      return response;
    });
    try {
      return await finishingRoom;
    } finally {
      finishingRoom = null;
    }
  }

  function requireMediaSdk() {
    if (!state.mediaSdkReady || state.shuttingDown) {
      throw new Error('Media engine disconnected. Restart TikTok Rust Lite.');
    }
  }

  async function releaseRecordingAudio() {
    const audioId = state.recordingPcmId;
    state.recordingPcmId = null;
    if (audioId) await callMediaSdk('ls_audio.RemoveAudio', { audioId });
  }

  // The recording muxer waits for track 1 before flushing video. Use the
  // SDK's planar PCM input (1.41.2 sound effects), never a user's mic.
  async function createRecordingAudio() {
    if (state.audioChannelMap.size) return;
    const { audioId } = await callMediaSdk('ls_audio.CreatePCMAudio', {
      audioUniAttr: { type: 3, audioTrack: 1, settingParam: { monitorType: 1 }, captureParam: {} },
    });
    if (!audioId || audioId === '0') throw new Error('Could not create the silent recording track.');
    state.recordingPcmId = audioId;
    const frames = 4800;
    const silence = Buffer.alloc(frames * Float32Array.BYTES_PER_ELEMENT);
    await callMediaSdk('ls_audio.UpdatePCM', {
      audioId,
      captureParam: { samplePerSec: 48000, frames, channels: 2, audioFormat: 8, channelLayout: 2, planes: 2 },
      buffer: { bufferL: silence, bufferR: silence },
    });
  }

  return {
  'bridge.ping': async () => ({
    pong: true,
    version: app.getVersion(),
    aid: TIKTOK_STUDIO_AID,
    ttnetReady: state.ttnetReady,
    metaSecReady: state.metaSecReady,
    mediaSdkReady: state.mediaSdkReady,
    previewEnabled: state.previewEnabled,
    pid: process.pid,
    mediaServerPid: state.mediaServerPid,
  }),

  'webcast.httpDnsSelect': async (params) => {
    const endpoint =
      params.endpointUrl || 'https://live-studio-httpdns.tiktokv.com/v1/select_node';
    return ttFetchJson(endpoint, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: String(params.requestJson || '{}'),
    });
  },

  'webcast.getLiveInfo': async () => {
    return ttFetchJson(`${state.webcastBaseUrl}/webcast/anchor/live_info/get/`);
  },

  'webcast.getCreateInfo': async () => {
    return ttFetchJson(`${state.webcastBaseUrl}/webcast/room/create_info/`);
  },

  // Exact port of module 763030 nv() in static/js/async/30186.09d686bd.js (/webcast/room/hashtag/list/)
  'webcast.getGameTags': async () => {
    await syncSessionCookiesAcrossDomains().catch(() => {});
    const hostCandidates = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);

    let lastErr = null;
    for (const host of hostCandidates) {
      try {
        const resp = await ttFetchJson(`${host}/webcast/room/hashtag/list/`);
        if (resp && resp.status_code === 0 && resp.data) {
          state.webcastBaseUrl = host;
          state.lastHashtagCatalog = boostFeed.parseHashtagListResponse(resp);
          const parseTags =
            typeof parseGameTagsResponse === 'function'
              ? parseGameTagsResponse
              : boostFeed.parseGameTagsResponse;
          return parseTags(resp);
        }
        if (resp && resp.status_code !== 0) {
          lastErr = new Error(
            (resp.data && (resp.data.prompts || resp.data.message)) ||
              `get hashtag list failed (status_code=${resp.status_code})`
          );
        }
      } catch (err) {
        lastErr = err;
      }
    }
    if (lastErr) {
      throw lastErr;
    }
    return { tags: [] };
  },

  // Exact port of getCreateRoomParams (H in 30186.09d686bd.js) + sr() (/webcast/room/create/ in 8504.a255e9e0.js)
  'webcast.createRoom': trackRoomCreation(async (params = {}) => {
    await syncSessionCookiesAcrossDomains().catch(() => {});

    const hostCandidates = Array.from(
      new Set(['https://webcast.tiktokv.com', state.webcastBaseUrl, state.regionalWebcastBaseUrl])
    ).filter(Boolean);

    let createInfo = null;
    let activeHost = state.webcastBaseUrl || 'https://webcast.tiktokv.com';
    for (const host of hostCandidates) {
      try {
        const ci = await ttFetchJson(`${host}/webcast/room/create_info/`);
        if (ci && ci.status_code === 0 && ci.data) {
          createInfo = ci.data;
          activeHost = host;
          state.webcastBaseUrl = host;
          break;
        }
      } catch (err) { ctx.debugBridgeCatch?.('stream.createInfo', err); }
    }

    let hashtagCatalog =
      state.lastHashtagCatalog && typeof state.lastHashtagCatalog === 'object'
        ? state.lastHashtagCatalog
        : null;
    let liveInfo = null;
    let lastFailed10011Attempt = null;
    const createHosts = Array.from(new Set([activeHost, ...hostCandidates]));

    let lastResp = null;
    for (let hostIdx = 0; hostIdx < createHosts.length; hostIdx += 1) {
      const host = createHosts[hostIdx];
      const hasFallbackHost = hostIdx < createHosts.length - 1;
      if (hostIdx > 0) {
        fragmentAllowed = false;
        try {
          const regionalCi = await ttFetchJson(`${host}/webcast/room/create_info/`);
          if (regionalCi && regionalCi.status_code === 0 && regionalCi.data) {
            createInfo = regionalCi.data;
            fragmentAllowed = [true, 1, '1'].includes(createInfo.can_show_fragment);
          }
        } catch (err) { ctx.debugBridgeCatch?.('stream.regionalCreateInfo', err); }
      }
      if (hostIdx === 0) fragmentAllowed = [true, 1, '1'].includes(createInfo?.can_show_fragment);
      const hostFirstAttempt = boostFeed.buildCreateRoomFormParams({
        params,
        createInfo,
        hashtagCatalog,
        liveInfo,
        isRetry: Boolean(lastFailed10011Attempt),
        previousAttempt: lastFailed10011Attempt,
      });

      requireMediaSdk();
      try {
        const resp = await ttFetchJson(`${host}/webcast/room/create/`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
          body: hostFirstAttempt.body,
        });
        lastResp = resp;
        if (resp && typeof resp.status_code === 'number') {
          state.webcastBaseUrl = host;
          if (resp.status_code !== 0 && resp.status_code !== 10011) {
            // Multi-guest RTC is on by default; if this account/region
            // rejects room creation with it, retry once without RTC so
            // going live never breaks because of the guest slot.
            try {
              const noRtcAttempt = boostFeed.buildCreateRoomFormParams({
                params,
                createInfo,
                hashtagCatalog,
                liveInfo,
                isRetry: Boolean(lastFailed10011Attempt),
                previousAttempt: lastFailed10011Attempt,
                rtcNetEnabled: false,
              });
              const noRtcResp = await ttFetchJson(`${host}/webcast/room/create/`, {
                method: 'POST',
                headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
                body: noRtcAttempt.body,
              });
              if (noRtcResp && noRtcResp.status_code === 0) {
                return noRtcResp;
              }
            } catch (err) { ctx.debugBridgeCatch?.('stream.createRoomNoRtcFallback', err); }
          }
          if (resp.status_code === 10011) {
            lastFailed10011Attempt = hostFirstAttempt;
            const [hashtagResp, liveInfoResp] = await Promise.all([
              ttFetchJson(`${host}/webcast/room/hashtag/list/`).catch(() => null),
              ttFetchJson(`${host}/webcast/anchor/live_info/get/`).catch(() => null),
            ]);
            if (hashtagResp && hashtagResp.status_code === 0 && hashtagResp.data) {
              hashtagCatalog = boostFeed.parseHashtagListResponse(hashtagResp);
              state.lastHashtagCatalog = hashtagCatalog;
            }
            if (liveInfoResp && typeof liveInfoResp === 'object') {
              liveInfo = liveInfoResp;
            }
            const retryAttempt = boostFeed.buildCreateRoomFormParams({
              params,
              createInfo,
              hashtagCatalog,
              liveInfo,
              isRetry: true,
              previousAttempt: hostFirstAttempt,
            });
            requireMediaSdk();
            try {
              const retryResp = await ttFetchJson(`${host}/webcast/room/create/`, {
                method: 'POST',
                headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
                body: retryAttempt.body,
              });
              if (retryResp && typeof retryResp.status_code === 'number') {
                lastResp = retryResp;
                state.webcastBaseUrl = host;
                if (retryResp.status_code === 10011 && hasFallbackHost) {
                  continue;
                }
                return retryResp;
              }
            } catch {
              // Preserve the original 10011 server response if no fallback host remains.
            }
            if (hasFallbackHost) {
              continue;
            }
          }
          return resp;
        }
      } catch (err) {
        lastResp = { status_code: -1, data: { message: String(err) } };
      }
    }
    return lastResp || { status_code: -1, data: { message: 'No response from Webcast server' } };
  }),

  'webcast.highlight': async ({ roomId }) => ({ result: await highlight.cut(roomId) }),
  'webcast.highlightKey': async params => ({ registered: highlight.bind(params) }),

  'webcast.pingAnchor': async (params) => {
    const form = new URLSearchParams();
    form.set('room_id', String(params.roomId || ''));
    form.set('status', String(params.status || 2));
    form.set('stream_id', String(params.streamId || ''));
    return ttFetchJson(`${state.webcastBaseUrl}/webcast/room/ping/anchor/`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
      body: form.toString(),
    });
  },

  'webcast.finishRoom': finishRoom,

  'mediasdk.init': async (params) => initMediaSdk(params),

  // Real local file recording via MediaSDK STREAM_RECORD_FFMPEG (2) + START_RECORD (1)
  'mediasdk.startRecording': async (params = {}) => {
    await initMediaSdk();
    if (!state.activeCanvasId || !state.activeVisualIds.length) {
      throw new Error('Add at least one visible source before recording');
    }
    if (state.activeRecordStreamId) {
      throw new Error('A recording is already active.');
    }

    const outDir = String(
      params.outputDir || path.join(os.homedir(), 'Videos', 'TikTok Rust Lite')
    ).trim();
    const rawExt = String(params.format || 'mp4').trim().toLowerCase();
    const ext = ['mp4', 'mkv', 'flv'].includes(rawExt) ? rawExt : 'mp4';
    fs.mkdirSync(outDir, { recursive: true });

    const now = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    const stamp = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}_${pad(
      now.getHours()
    )}-${pad(now.getMinutes())}-${pad(now.getSeconds())}`;
    const outputPath = String(params.outputPath || path.join(outDir, `recording_${stamp}.${ext}`));
    fs.mkdirSync(path.dirname(outputPath), { recursive: true });

    const { videoEncoders, audioEncoders } = await enumerateMediaEncoders();

    const hwHints = {
      cpuCount: os && typeof os.cpus === 'function' ? (os.cpus() || []).length : 0,
      totalMemBytes: os && typeof os.totalmem === 'function' ? os.totalmem() : 0,
    };
    const built = buildRecordStreamConfig({
      streamId: `rec_${Date.now()}`,
      outputPath,
      width: Number(params.width) || state.canvasWidth || 1920,
      height: Number(params.height) || state.canvasHeight || 1080,
      bitrateKbps: Number(params.bitrateKbps) || 8000,
      audioBitrateKbps: Number(params.audioBitrateKbps) || 256,
      preferredVideoCodec: params.videoCodec || '',
      preferredAudioCodec: params.audioCodec || '',
      availableVideoEncoders: videoEncoders,
      availableAudioEncoders: audioEncoders,
      hwHints,
    });

    await waitForActiveVisualTextures(300, 700).catch(() => {});
    await checkAllDynamicVisualsForSizeChanges({ forceRefresh: true }).catch(() => {});
    try {
      requireMediaSdk();
      await createRecordingAudio();
      requireMediaSdk();
      await callMediaSdk('ls_rtmp.StartStream', {
        streams: [built.streamConfig],
        reason: 1, // START_RECORD
      });
      requireMediaSdk();
    } catch (err) {
      await releaseRecordingAudio();
      throw err;
    }

    state.activeRecordStreamId = built.streamConfig.streamId;
    state.activeRecordOutputPath = outputPath;
    state.isRecording = true;
    state.recordStartedAtMs = Date.now();

    return {
      started: true,
      streamId: built.streamConfig.streamId,
      outputPath,
      videoEncoder: built.resolvedVideo.codecName,
      audioEncoder: built.resolvedAudio.codecName,
    };
  },

  'mediasdk.stopRecording': async () => {
    const sid = String(state.activeRecordStreamId || '');
    const outputPath = state.activeRecordOutputPath || '';
    requireMediaSdk();
    if (!sid || !outputPath || state.stoppingRecording) throw new Error('No active recording to finalize.');
    state.stoppingRecording = true;
    // StopStream acknowledges while FFmpeg still owns the file. Wait for
    // this recorder's trailer before releasing audio or exiting the app.
    let finish;
    const closed = new Promise(resolve => { finish = resolve; });
    const onStop = (evt, classified) => {
      if (evt.streamId !== sid && state.mediaSdkReady) return;
      if (classified.status === 'disconnected') finish(null);
      if (classified.status === 'error') finish(classified.errorMessage || 'Recording failed.');
    };
    streamEventListeners.add(onStop);
    let timeout;
    try {
      await callMediaSdk('ls_rtmp.StopStream', {
        streamIds: [sid],
        reason: 2, // STOP_NORMAL
      });
      requireMediaSdk();
      timeout = setTimeout(() => finish('Timed out waiting for the recording to close.'), 4500);
      const failure = await closed;
      if (failure) throw new Error(failure);
    } finally {
      clearTimeout(timeout);
      streamEventListeners.delete(onStop);
      state.activeRecordStreamId = null;
      state.activeRecordOutputPath = '';
      state.isRecording = false;
      state.stoppingRecording = false;
      state.recordStartedAtMs = 0;
      await releaseRecordingAudio();
    }
    requireMediaSdk();
    if (!fs.statSync(outputPath, { throwIfNoEntry: false })?.size) {
      throw new Error('No recording data was written. Check the source and output folder.');
    }
    return { stopped: true, outputPath };
  },

  'mediasdk.selfCheckEncoders': async (params = {}) => {
    await initMediaSdk({
      width: Number(params.width) || state.canvasWidth || 1920,
      height: Number(params.height) || state.canvasHeight || 1080,
      fps: Number(params.fps) || state.canvasFps || 60,
    });
    const { audioEncoders, videoEncoders } = await enumerateMediaEncoders();
    if (audioEncoders.length === 0 || videoEncoders.length === 0) {
      throw new Error(
        `MediaSDK encoder plugins missing (audioEncoders=${audioEncoders.length}, videoEncoders=${videoEncoders.length})`
      );
    }
    const hwHints = {
      cpuCount: os && typeof os.cpus === 'function' ? (os.cpus() || []).length : 0,
      totalMemBytes: os && typeof os.totalmem === 'function' ? os.totalmem() : 0,
    };
    const resolvedAudioCodec = resolveAudioEncoder(
      audioEncoders,
      params.audioCodecName,
      params.audioBitrateKbps || 256
    );
    const resolvedVideoCodec = resolveVideoEncoder(
      videoEncoders,
      params.videoCodecName,
      params.bitrateKbps || 6000,
      hwHints
    );
    return {
      audioEncoders,
      videoEncoders,
      resolvedAudioCodec,
      resolvedVideoCodec,
    };
  },

  'mediasdk.startBwProbe': async (params) => {
    await initMediaSdk();
    const rawStream =
      typeof params.streamConfigJson === 'string'
        ? JSON.parse(params.streamConfigJson)
        : params.stream;
    const streamObj = JSON.parse(JSON.stringify(rawStream || {}));
    if (!Number(streamObj.audioTrack)) {
      streamObj.audioTrack = 1;
    }
    if (streamObj.fallbackStreamInfo == null) delete streamObj.fallbackStreamInfo;
    if (streamObj.audioCodec == null) delete streamObj.audioCodec;
    if (streamObj.strategy == null) delete streamObj.strategy;
    return callMediaSdk('ls_rtmp.StartBwProbeStream', { stream: streamObj });
  },

  'mediasdk.stopBwProbe': async (params) => {
    if (!state.mediaSdkReady) return { stopped: true };
    return callMediaSdk('ls_rtmp.StopBwProbeStream', { streamId: String(params.streamId || '') });
  },

  'mediasdk.startStream': async (params = {}) => {
    const width = Number(params.width) || state.canvasWidth || 1920;
    const height = Number(params.height) || state.canvasHeight || 1080;
    const fps = Number(params.fps) || state.canvasFps || 60;
    // Match syncObsScene: switching modes here would discard the preflighted visuals.
    const layoutMode = height > width ? 1 : 0;

    await initMediaSdk({ width, height, fps });
    await ensureCanvasReady(width, height, fps, layoutMode);
    await ensureHeadlessSharedTextureSurface(width, height);

    // av_startup_filter.cc in mediasdk.dll waits for at least 1 audio packet on track_id 1 before
    // flushing WriteVideoFirstPacket. If the scene mixer has 0 audio channels, attach a muted
    // fallback WASAPI source on track 1 so video-only streams never stall at startup.
    if (state.audioChannelMap.size === 0) {
      try {
        let fallbackDev = null;
        let inputType = 2; // render loopback
        const defOut = await callMediaSdk('ls_audio.GetDefaultOutput', {}).catch(err => { ctx.debugBridgeCatch?.('ls_audio.GetDefaultOutput', err); return null; });
        if (defOut && defOut.audioDevice && defOut.audioDevice.id) {
          fallbackDev = defOut.audioDevice;
          inputType = 2;
        } else {
          const defIn = await callMediaSdk('ls_audio.GetDefaultInput', {}).catch(err => { ctx.debugBridgeCatch?.('ls_audio.GetDefaultInput', err); return null; });
          if (defIn && defIn.audioDevice && defIn.audioDevice.id) {
            fallbackDev = defIn.audioDevice;
            inputType = 1;
          }
        }
        if (fallbackDev && fallbackDev.id) {
          const silentSetting = { volume: 0, mute: true, syncOffset: 0, downMixMono: false };
          const createdSilent = await callMediaSdk('ls_audio.CreateWASAudio', {
            audioUniAttr: {
              type: 1, // AUDIO_WAS
              audioTrack: 1, // AUDIO_TRACK_0
              device: fallbackDev,
              settingParam: silentSetting,
              captureParam: {},
            },
            audioInputType: inputType,
            isLyrax: false,
          }).catch(() => null);
          if (createdSilent && createdSilent.audioId) {
            const capResp = await callMediaSdk('ls_audio.StartAudioCapture', {
              audioId: createdSilent.audioId,
            }).catch(() => null);
            state.audioChannelMap.set('__auto_silent_track1__', {
              audioId: createdSilent.audioId,
              audioCaptureId: capResp && capResp.audioCaptureId ? String(capResp.audioCaptureId) : '',
              kind: inputType === 2 ? 'speaker' : 'mic',
              deviceId: String(fallbackDev.id),
              isLyrax: false,
            });
            state.activeAudioIds = Array.from(state.audioChannelMap.values()).map((v) => v.audioId);
          }
        }
      } catch (err) { ctx.debugBridgeCatch?.('stream.audioFallback', err); }
    }

    // ensureCanvasReady already configured the mix. Reapplying it here resets live textures.
    const { audioEncoders, videoEncoders } = await enumerateMediaEncoders();
    if (audioEncoders.length === 0 || videoEncoders.length === 0) {
      throw new Error(
        `MediaSDK encoder plugins unavailable (audio=${audioEncoders.length}, video=${videoEncoders.length})`
      );
    }

    const rawCfg =
      typeof params.streamConfigJson === 'string'
        ? JSON.parse(params.streamConfigJson)
        : params.streamConfig || {};

    const requestedVideoName =
      params.videoCodecName || (rawCfg.videoCodec && rawCfg.videoCodec.codecName) || '';
    const requestedAudioName =
      params.audioCodecName || (rawCfg.audioCodec && rawCfg.audioCodec.codecName) || '';
    const requestedVideoBitrate =
      Number(params.bitrateKbps) || Number(rawCfg.videoCodec && rawCfg.videoCodec.bitrate) || 6000;
    const requestedAudioBitrate =
      Number(params.audioBitrateKbps) ||
      Number(rawCfg.audioCodec && rawCfg.audioCodec.bitrate) ||
      256;
    const hwHints = {
      cpuCount: os && typeof os.cpus === 'function' ? (os.cpus() || []).length : 0,
      totalMemBytes: os && typeof os.totalmem === 'function' ? os.totalmem() : 0,
    };

    const resolvedAudio = resolveAudioEncoder(
      audioEncoders,
      requestedAudioName,
      requestedAudioBitrate
    );
    const resolvedVideo = resolveVideoEncoder(
      videoEncoders,
      requestedVideoName,
      requestedVideoBitrate,
      hwHints
    );

    const streamCfg = normalizeStartStreamConfig(
      {
        ...params,
        width,
        height,
        fps,
        streamConfig: rawCfg,
      },
      resolvedVideo,
      resolvedAudio
    );

    const streamId = String(streamCfg.streamId || '').trim();
    if (!streamId || !streamCfg.streamInfo || !streamCfg.streamInfo.url) {
      throw new Error('StartStream requires a valid streamId and ingest streamInfo.url');
    }

    if (state.activeStreamId) {
      await callMediaSdk('ls_rtmp.StopStream', {
        streamIds: [String(state.activeStreamId)],
        reason: 2, // STOP_NORMAL
      }).catch(() => {});
    }

    const roomId = String(
      params.roomId || (streamCfg.streamInfo && streamCfg.streamInfo.cipher) || ''
    ).trim();
    if (roomId) {
      await callMediaSdk('ls_rtmp.SetStreamRoomID', { roomId }).catch(() => {});
    }

    requireMediaSdk();
    state.activeStreamId = streamId;
    state.isStreaming = false;
    ctx.captureGuard.takeScreenChecks();
    state.lastStreamError = null;
    state.lastStreamEvent = null;
    state.seiSentForStreamId = null;
    state.activeVideoEncoder = resolvedVideo.codecName;
    state.activeAudioEncoder = resolvedAudio.codecName;

    await waitForActiveVisualTextures(250, 650).catch(() => {});
    await checkAllDynamicVisualsForSizeChanges({ forceRefresh: true }).catch(() => {});
    requireMediaSdk();
    if (state.activeStreamId !== streamId) throw new Error('Stream start was cancelled.');
    const requestedConfirmMs = Number(params.confirmTimeoutMs);
    const waitTimeoutMs =
      Number.isFinite(requestedConfirmMs) && requestedConfirmMs > 0
        ? Math.max(50, Math.round(requestedConfirmMs))
        : 20000;

    let cleanupWait = () => {};
    let startPollLoop = () => {};
    const confirmationPromise = new Promise((resolve, reject) => {
      let settled = false;
      let notStreamingPolls = 0;
      let pollTimer = null;
      let transportConnected = false;

      const finishOk = (reason) => {
        if (settled) return;
        settled = true;
        cleanupWait();
        resolve(reason);
      };

      const finishErr = (err) => {
        if (settled) return;
        settled = true;
        cleanupWait();
        reject(err instanceof Error ? err : new Error(String(err)));
      };

      const timeoutTimer = setTimeout(() => {
        const fallbackMsg = transportConnected
          ? 'No outgoing video confirmed. Check the capture source and encoder, then try again.'
          : 'Could not connect to TikTok LIVE server. Check your internet connection and try again.';
        finishErr(new Error(state.lastStreamError || fallbackMsg));
      }, waitTimeoutMs);

      const onStreamEvt = (evt, classified) => {
        if (evt && evt.streamId && String(evt.streamId) !== streamId) return;
        if (classified.status === 'connected') {
          transportConnected = true;
        }
        // A successful handshake does not mean the encoder has sent a video frame.
        if (classified.status === 'error') {
          finishErr(new Error(classified.errorMessage || 'Stream start failed.'));
        }
      };

      streamEventListeners.add(onStreamEvt);

      startPollLoop = () => {
        if (settled) return;
        let pollInFlight = false;
        pollTimer = setInterval(async () => {
          if (settled || pollInFlight) return;
          pollInFlight = true;
          try {
            const inProc = await callMediaSdk(
              'ls_rtmp.IsStreamInProcess',
              { streamId },
              2000
            ).catch(() => null);
            if (settled) return;

            if (state.lastStreamError) {
              finishErr(new Error(state.lastStreamError));
              return;
            }

            if (inProc && inProc.isStreaming === false) {
              notStreamingPolls += 1;
              if (notStreamingPolls >= 2) {
                finishErr(
                  new Error(
                    state.lastStreamError ||
                      `MediaSDK stream ${streamId} exited before connection completed`
                  )
                );
              }
              return;
            }

            if (inProc?.isStreaming === true || (!inProc && state.isStreaming)) {
              notStreamingPolls = 0;

              const stat = await callMediaSdk(
                'ls_rtmp.GetActiveStatistic',
                { streamId },
                2000
              ).catch(() => null);
              if (settled) return;

              if (capture.hasSentVideo(stat)) {
                state.isStreaming = true;
                finishOk('GetActiveStatistic');
              }
            }
          } finally {
            pollInFlight = false;
          }
        }, 250);
      };

      cleanupWait = () => {
        clearTimeout(timeoutTimer);
        if (pollTimer) {
          clearInterval(pollTimer);
          pollTimer = null;
        }
        streamEventListeners.delete(onStreamEvt);
      };
    });

    try {
      // A disconnect can reject both the RPC and its event listener in the same callback.
      await Promise.all([
        callMediaSdk('ls_rtmp.StartStream', {
          streams: [streamCfg],
          reason: 0, // START_STREAM
        }).then(startPollLoop),
        confirmationPromise,
      ]);
      requireMediaSdk();
      if (state.activeStreamId !== streamId) throw new Error('Stream start was cancelled.');
      state.isStreaming = true;
      if (activeRoom && activeRoom.id === roomId) activeRoom.startedAt ??= readPerfClockMs();
      // Startup can replace display state after preflight. Don't delay RTMP confirmation.
      void ctx.captureGuard.auditProgram?.(true);
      if (state.seiSentForStreamId !== streamId) {
        state.seiSentForStreamId = streamId;
        await pushLiveStudioSei(width, height);
      }
      requireMediaSdk();
      if (state.activeStreamId !== streamId || !state.isStreaming) {
        throw new Error(state.lastStreamError || 'Stream stopped during startup.');
      }

      return {
        started: true,
        streamId,
        videoEncoder: resolvedVideo.codecName,
        audioEncoder: resolvedAudio.codecName,
        bridgePid: process.pid,
        mediaServerPid: state.mediaServerPid,
      };
    } catch (err) {
      cleanupWait();
      if (!state.mediaSdkReady || state.activeStreamId !== streamId) throw err;
      const errMsg = err instanceof Error ? err.message : String(err);
      state.isStreaming = false;
      state.lastStreamError = errMsg;
      state.activeStreamId = null;
      await callMediaSdk('ls_rtmp.StopStream', {
        streamIds: [streamId],
        reason: 2, // STOP_NORMAL
      }).catch(() => {});
      if (roomId) {
        await callMediaSdk('ls_rtmp.SetStreamRoomID', { roomId: '' }).catch(() => {});
      }
      throw err instanceof Error ? err : new Error(errMsg);
    }
  },

  'mediasdk.stopStream': async (params = {}) => {
    const sid = String(params.streamId || state.activeStreamId || '');
    state.isStreaming = false;
    state.activeStreamId = null;
    state.seiSentForStreamId = null;
    cachedSdkDeviceInfo = null;
    cachedSdkDeviceInfoAt = 0;
    cachedSdkDeviceInfoPid = null;
    requireMediaSdk();
    if (!sid) throw new Error('No active stream to stop.');
    const res = await callMediaSdk('ls_rtmp.StopStream', {
      streamIds: [sid],
      reason: 2, // STOP_NORMAL
    });
    await callMediaSdk('ls_rtmp.SetStreamRoomID', { roomId: '' }).catch(() => {});
    requireMediaSdk();
    return { stopped: true, sdkResult: res };
  },

  'mediasdk.setAbrConfig': async (params) => {
    return callMediaSdk('ls_rtmp.ABRConfig', {
      streamId: String(params.streamId || state.activeStreamId || ''),
      offset: Number(params.offset) || 0,
    });
  },

  'mediasdk.reconfigVideo': async (params) => {
    // Never apply a mismatched layout to a live canvas, including stale requests.
    if (!state.activeStreamId || params.streamId !== state.activeStreamId ||
        Number(params.width) !== state.canvasWidth || Number(params.height) !== state.canvasHeight ||
        !(Number(params.fps) > 0 && Number(params.fps) <= state.canvasFps)) {
      throw new Error('LIVE adaptation must preserve the active canvas and frame rate limit.');
    }
    return callMediaSdk('ls_videoqualitymanager.ReconfigVideoOutput', {
      streamId: String(params.streamId || state.activeStreamId || ''),
      width: state.canvasWidth,
      height: state.canvasHeight,
      fps: Number(params.fps),
      reason: String(params.reason || 'perf'),
      abrStrategy: String(params.abrStrategy || '{}'),
    });
  },

  'mediasdk.getStats': async (params = {}) => {
    if (!state.mediaSdkReady) {
      cachedSdkDeviceInfo = null;
      cachedSdkDeviceInfoAt = 0;
      cachedSdkDeviceInfoPid = null;
      return {
        ready: false,
        isStreaming: false,
        lastStreamError: state.lastStreamError || null,
        perf: {},
        rtmp: {},
      };
    }
    const sid = String(params.streamId || state.activeStreamId || '');
    const shouldQueryDeviceInfo = Boolean(sid || state.isStreaming);
    const currentServerPid = state.mediaServerPid ?? null;
    const nowMs = readPerfClockMs();
    let deviceInfoPromise = Promise.resolve(null);
    if (shouldQueryDeviceInfo) {
      const cacheFresh =
        cachedSdkDeviceInfoAt > 0 &&
        cachedSdkDeviceInfoPid === currentServerPid &&
        nowMs >= cachedSdkDeviceInfoAt &&
        nowMs - cachedSdkDeviceInfoAt < DEVICE_INFO_CACHE_TTL_MS;
      if (cacheFresh) {
        deviceInfoPromise = Promise.resolve(cachedSdkDeviceInfo);
      } else if (inflightSdkDeviceInfo) {
        deviceInfoPromise = inflightSdkDeviceInfo;
      } else {
        const fetchedAt = nowMs;
        inflightSdkDeviceInfo = callMediaSdk('ls_config.GetDeviceInfo', {})
          .then((res) => {
            const normalizedRes = res && typeof res === 'object' ? res : null;
            cachedSdkDeviceInfo = normalizedRes;
            cachedSdkDeviceInfoAt = fetchedAt;
            cachedSdkDeviceInfoPid = currentServerPid;
            return normalizedRes;
          })
          .catch(() => {
            cachedSdkDeviceInfo = null;
            cachedSdkDeviceInfoAt = fetchedAt;
            cachedSdkDeviceInfoPid = currentServerPid;
            return null;
          })
          .finally(() => {
            inflightSdkDeviceInfo = null;
          });
        deviceInfoPromise = inflightSdkDeviceInfo;
      }
    }
    const [rawPerf, rtmp, inProc, deviceInfo] = await Promise.all([
      callMediaSdk('ls_config.GetPerformance', {}).catch(() => ({})),
      sid ? callMediaSdk('ls_rtmp.GetActiveStatistic', { streamId: sid }).catch(() => ({})) : {},
      sid ? callMediaSdk('ls_rtmp.IsStreamInProcess', { streamId: sid }).catch(err => { ctx.debugBridgeCatch?.('ls_rtmp.IsStreamInProcess', err); return null; }) : null,
      deviceInfoPromise,
    ]);
    requireMediaSdk();
    let isStreaming = false;
    if (sid && sid === state.activeStreamId) {
      if (inProc && typeof inProc.isStreaming === 'boolean') {
        isStreaming = inProc.isStreaming;
        state.isStreaming = isStreaming;
      } else {
        isStreaming = Boolean(state.isStreaming);
      }
    } else if (!sid && state.isStreaming) {
      isStreaming = true;
    }
    const perf = streamAudio.normalizeMediaSdkPerf(rawPerf, deviceInfo);
    const screenChecks = ctx.captureGuard?.takeScreenChecks?.();
    if (isStreaming) ctx.captureGuard?.monitor?.();
    return {
      ready: true,
      isStreaming,
      screenChecks,
      lastStreamError: state.lastStreamError || null,
      videoEncoder: state.activeVideoEncoder || null,
      audioEncoder: state.activeAudioEncoder || null,
      perf,
      rtmp,
    };
  },

  'bridge.shutdown': async () => {
    await gracefulShutdown();
    return { shuttingDown: true };
  },
  };
}

createStreamRpcHandlers.normalizeMediaSdkPerf = streamAudio.normalizeMediaSdkPerf;

module.exports = createStreamRpcHandlers;
