'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const BLOAT_EXCLUSIONS = Object.freeze([
  'lynx.dll',
  'lynx_core.js',
  'aisdk',
  'AISDK_Client.node',
  'ggml-vulkan.dll',
  'onnxruntime.dll',
  'static',
  'locales',
  'plugins',
  'live_interaction_sdk_rs_nodejs',
  'tt_crash_reporter.exe',
  'parfait_crash_handler.exe',
]);

const PROTO_TO_OBJECT_OPTS = {
  longs: String,
  defaults: true,
  arrays: false,
  objects: false,
  oneofs: false,
};

// Provenance: TikTok LIVE Studio 1.41.2 resources/app/electron/main-bundle.js (s8i.default_encoder_configs + rule_based_encoder_configs)
const DEFAULT_VIDEO_ENCODER_CONFIGS = Object.freeze({
  ByteVC0: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'superfast', rate_control: 'ABR' }),
  ByteVC1: Object.freeze({ b_frames: 3, key_sec: 2, preset: 'ultrafast', rate_control: 'ABR' }),
  H264_QSV: Object.freeze({ b_frames: 3, key_sec: 2, rate_control: 'AVBR' }),
  H264_QSV_EX: Object.freeze({ b_frames: 0, key_sec: 2, rate_control: 'AVBR' }),
  HEVC_QSV: Object.freeze({ b_frames: 3, key_sec: 2, rate_control: 'VBR' }),
  HEVC_QSV_EX: Object.freeze({ b_frames: 3, key_sec: 2, rate_control: 'VBR' }),
  // Dedicated NVENC silicon HD profile (TikTok LIVE Studio 1.41.2 s8i.default_encoder_configs):
  // preset='p4', b_frames=2, key_sec=2, and VBR run 100% on the dedicated NVENC ASIC while
  // lookahead=0 & temporal_aq=false keep CUDA shader cores free for games on entry and high GPUs.
  // nv_h264/hevc_video_encoder_source.dll clamps b_frames against hardware caps on older GPUs.
  H264_NVENC: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'p4',
    rate_control: 'VBR',
    lookahead: 0,
    temporal_aq: false,
  }),
  H264_NVENC_EX: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'p4',
    rate_control: 'VBR',
    lookahead: 0,
    temporal_aq: false,
  }),
  H264_AMF: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'quality', rate_control: 'VBR' }),
  H264_AMF_EX: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'quality',
    rate_control: 'VBR_PEAK',
  }),
  HEVC_NVENC: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'p4',
    rate_control: 'VBR',
    temporal_aq: false,
    lookahead: 0,
  }),
  HEVC_NVENC_EX: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'p4',
    rate_control: 'VBR',
    temporal_aq: false,
    lookahead: 0,
  }),
  HEVC_AMF: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'quality', rate_control: 'CBR' }),
  HEVC_AMF_EX: Object.freeze({
    b_frames: 2,
    key_sec: 2,
    preset: 'quality',
    rate_control: 'VBR_PEAK',
  }),
  H264_HW: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'ultrafast', rate_control: 'ABR' }),
  H265_HW: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'ultrafast', rate_control: 'ABR' }),
  H264_SW: Object.freeze({ b_frames: 0, key_sec: 2, preset: 'superfast', rate_control: 'ABR' }),
  H265_SW: Object.freeze({ b_frames: 3, key_sec: 2, preset: 'ultrafast', rate_control: 'ABR' }),
});

// H264_QSV_EX is marked disable:true in TikTok LIVE Studio 1.41.2 s8i.default_encoder_configs
const DISABLED_VIDEO_ENCODERS = new Set(['H264_QSV_EX']);

const H264_ENCODER_PRIORITY = Object.freeze([
  'H264_NVENC_EX',
  'H264_NVENC',
  'H264_QSV',
  'H264_AMF_EX',
  'H264_AMF',
  'H264_HW',
  'ByteVC0',
  'H264_SW',
  'HEVC_NVENC_EX',
  'HEVC_NVENC',
  'HEVC_QSV',
  'HEVC_AMF_EX',
  'HEVC_AMF',
  'ByteVC1',
  'H265_SW',
]);

const HEVC_ENCODER_PRIORITY = Object.freeze([
  'HEVC_NVENC_EX',
  'HEVC_NVENC',
  'HEVC_QSV',
  'HEVC_QSV_EX',
  'HEVC_AMF_EX',
  'HEVC_AMF',
  'H265_HW',
  'ByteVC1',
  'H265_SW',
]);

const SOFTWARE_ENCODER_PRIORITY = Object.freeze(['ByteVC0', 'H264_SW', 'ByteVC1', 'H265_SW']);

// Provenance: mediasdk_proto.json ls_state.STREAM_OUTPUT_ACTION & ls_state.STREAM_OUTPUT_CODE
const STREAM_OUTPUT_ACTION = Object.freeze({
  OUTPUT_ACTION_UNDEFINED: 0,
  OUTPUT_ACTION_CONNECTING: 1,
  OUTPUT_ACTION_CONNECTED: 2,
  OUTPUT_ACTION_DISCONNECTING: 3,
  OUTPUT_ACTION_DISCONNECTED: 4,
  OUTPUT_ACTION_RECONNECTING: 5,
  OUTPUT_ACTION_ENCODE_FAILED: 6,
  OUTPUT_ACTION_FIRST_FRAME: 13,
  OUTPUT_ACTION_OPTIMIZE_IP: 14,
  OUTPUT_ACTION_EVENT_TRACK: 17,
  OUTPUT_ACTION_TRANSMIT_PULL_ERROR: 18,
  OUTPUT_ACTION_TRANSMIT_NO_AUDIO_STREAM: 19,
  OUTPUT_ACTION_TRANSMIT_NO_VIDEO_STREAM: 20,
  OUTPUT_ACTION_TRANSMIT_AUDIO_VOLUME: 21,
  OUTPUT_ACTION_FALLBACK: 24,
  OUTPUT_ACTION_FALLBACK_SUCCESS: 29,
});

const STREAM_OUTPUT_ACTION_NAMES = Object.freeze(
  Object.fromEntries(Object.entries(STREAM_OUTPUT_ACTION).map(([k, v]) => [v, k]))
);

const STREAM_OUTPUT_CODE = Object.freeze({
  OUTPUT_SUCCESS: 0,
  OUTPUT_BAD_PATH: 1,
  OUTPUT_CONNECT_FAILED: 2,
  OUTPUT_INVALID_STREAM: 3,
  OUTPUT_DISCONNECTED: 4,
  OUTPUT_INVALID_VIDEO_CODEC: 5,
  OUTPUT_INVALID_PARAMETER: 6,
  OUTPUT_INVALID_CALL: 7,
  OUTPUT_UNSUPPORTED_FORMAT: 8,
  OUTPUT_FAILED: 9,
  OUTPUT_VIDEO_ENCODE_ERROR: 10,
  OUTPUT_MANUAL_RECONNECTION: 11,
  OUTPUT_CONNECT_RTMPS_FAILED: 12,
  OUTPUT_CONNECT_RTMPS_FAILED_CERT_VERIFY: 13,
  OUTPUT_CONNECT_DNS_ERROR: 14,
  OUTPUT_RECONNECT_OVERFLOW: 15,
  OUTPUT_INVALID_AUDIO_CODEC: 16,
});

const STREAM_OUTPUT_CODE_NAMES = Object.freeze(
  Object.fromEntries(Object.entries(STREAM_OUTPUT_CODE).map(([k, v]) => [v, k]))
);

const IMMEDIATE_FATAL_STREAM_CODES = new Set([
  STREAM_OUTPUT_CODE.OUTPUT_BAD_PATH,
  STREAM_OUTPUT_CODE.OUTPUT_INVALID_STREAM,
  STREAM_OUTPUT_CODE.OUTPUT_INVALID_VIDEO_CODEC,
  STREAM_OUTPUT_CODE.OUTPUT_INVALID_PARAMETER,
  STREAM_OUTPUT_CODE.OUTPUT_INVALID_CALL,
  STREAM_OUTPUT_CODE.OUTPUT_UNSUPPORTED_FORMAT,
  STREAM_OUTPUT_CODE.OUTPUT_FAILED,
  STREAM_OUTPUT_CODE.OUTPUT_VIDEO_ENCODE_ERROR,
  STREAM_OUTPUT_CODE.OUTPUT_RECONNECT_OVERFLOW,
  STREAM_OUTPUT_CODE.OUTPUT_INVALID_AUDIO_CODEC,
]);

const CONNECT_FAILURE_STREAM_CODES = new Set([
  STREAM_OUTPUT_CODE.OUTPUT_CONNECT_FAILED,
  STREAM_OUTPUT_CODE.OUTPUT_CONNECT_RTMPS_FAILED,
  STREAM_OUTPUT_CODE.OUTPUT_CONNECT_RTMPS_FAILED_CERT_VERIFY,
  STREAM_OUTPUT_CODE.OUTPUT_CONNECT_DNS_ERROR,
]);

// Provenance: MediaSDK_Server.exe (1.41.2 / LSNative 1.41.4) binary verification:
// - Layout::EnumAudioENC (file offset 7886224) emits legacy strings ["FAAC", "FFMEPG_AAC"].
// - MediaSDKControllerImplV2::MapStartStreamParam (file offset 7691960) maps:
//     "FDK_AAC"    -> "FDKAACAudioEncoderSource"
//     "FFMPEG_AAC" -> "FFmpegAACAudioEncoderSource"
//     "LYRAX_OPUS" -> "LyraxOpusAudioEncoderSource"
//   Passing raw "FAAC", "FFMEPG_AAC", or "aac" misses the C++ map and sets name:"", failing with
//   OUTPUT_INVALID_AUDIO_CODEC (code 16 / stream_director error 3).
const AUDIO_ENCODER_ENUM_NORMALIZATION = Object.freeze({
  FAAC: 'FDK_AAC',
  FDK_AAC: 'FDK_AAC',
  'FDK-AAC': 'FDK_AAC',
  FDKAACAUDIOENCODERSOURCE: 'FDK_AAC',
  FFMEPG_AAC: 'FFMPEG_AAC',
  FFMPEG_AAC: 'FFMPEG_AAC',
  FFMPEGAACAUDIOENCODERSOURCE: 'FFMPEG_AAC',
  LYRAX_OPUS: 'LYRAX_OPUS',
});

function normalizeEnumeratedAudioEncoders(enumeratedAudioEncoders) {
  if (!Array.isArray(enumeratedAudioEncoders)) return [];
  const out = [];
  const seen = new Set();
  for (const raw of enumeratedAudioEncoders) {
    const cleaned = String(raw || '').trim();
    if (!cleaned) continue;
    const mapped = AUDIO_ENCODER_ENUM_NORMALIZATION[cleaned.toUpperCase()] || cleaned;
    if (!seen.has(mapped)) {
      seen.add(mapped);
      out.push(mapped);
    }
  }
  return out;
}

function normalizeVideoCodecLabel(rawCodec, encoderName) {
  const s = String(rawCodec || '');
  if (s === '\u0001' || s === '1' || /^hevc|h265/i.test(s.trim())) {
    return 'hevc';
  }
  if (s === '\u0000' || s === '0' || /^h264|avc/i.test(s.trim())) {
    return 'h264';
  }
  const stripped = s.replace(/[\x00-\x1F\x7F]+/g, '').trim();
  if (stripped) return stripped;
  return /HEVC|H265|ByteVC1/i.test(String(encoderName || '')) ? 'hevc' : 'h264';
}

function resolveAudioEncoder(enumeratedAudioEncoders, requestedName, requestedBitrateKbps = 256) {
  const list = normalizeEnumeratedAudioEncoders(enumeratedAudioEncoders);
  const reqRaw = String(requestedName || '').trim();
  const reqMapped = reqRaw
    ? AUDIO_ENCODER_ENUM_NORMALIZATION[reqRaw.toUpperCase()] || reqRaw
    : '';
  const reqUpper = reqMapped.toUpperCase();
  const bitrate = Math.max(32, Math.round(Number(requestedBitrateKbps) || 256));

  let codecName = '';
  if (reqMapped && reqUpper !== 'AUTO' && reqUpper !== 'AAC') {
    const exact = list.find((item) => item === reqMapped);
    const ci = list.find((item) => item.toUpperCase() === reqUpper);
    if (exact) {
      codecName = exact;
    } else if (ci) {
      codecName = ci;
    } else if (reqMapped === 'FDK_AAC' || reqMapped === 'FFMPEG_AAC') {
      codecName = reqMapped;
    }
  }

  // Prefer FFMPEG_AAC on automatic selection (matching TikTok LIVE Studio 1.41.2 audioEnc default):
  // fdk_aac_audio_encoder_source.dll (RVA 0xd2dc) hardcodes AACENC_AOT=5 (HE-AAC v1 SBR, cutting
  // real spectrum above ~11-12 kHz), whereas ffmpeg_aac_audio_encoder_source.dll encodes full 20 kHz
  // AAC-LC with aac_coder="fast" at negligible CPU cost even on low-spec PCs.
  if (!codecName) {
    if (list.includes('FFMPEG_AAC')) {
      codecName = 'FFMPEG_AAC';
    } else if (list.includes('FDK_AAC')) {
      codecName = 'FDK_AAC';
    } else if (list.length > 0) {
      codecName = list[0];
    } else {
      codecName = 'FFMPEG_AAC';
    }
  }

  return { codecName, bitrate };
}

const LOW_SPEC_RAM_THRESHOLD_BYTES = Math.round(7.5 * 1024 * 1024 * 1024);

// Provenance: TikTok LIVE Studio 1.41.2 s8i.default_encoder_configs (ByteVC0 preset:"ultrafast") +
// rule_based_encoder_configs (hardware_level A/B/C -> ByteVC0 preset:"superfast").
function selectSoftwareVideoPreset(hwHints = {}) {
  const cpuCount = Number(hwHints && hwHints.cpuCount) || 0;
  const totalMemBytes = Number(hwHints && hwHints.totalMemBytes) || 0;
  if (
    (cpuCount > 0 && cpuCount < 8) ||
    (totalMemBytes > 0 && totalMemBytes < LOW_SPEC_RAM_THRESHOLD_BYTES)
  ) {
    return 'ultrafast';
  }
  return 'superfast';
}

function resolveVideoEncoder(
  enumeratedVideoEncoders,
  requestedName,
  requestedBitrateKbps = 6000,
  hwHints = {}
) {
  const rawList = Array.isArray(enumeratedVideoEncoders)
    ? enumeratedVideoEncoders
        .map((item) => {
          if (typeof item === 'string') {
            const trimmed = item.trim();
            return {
              name: trimmed,
              codec: normalizeVideoCodecLabel('', trimmed),
              hardware: !/^ByteVC|_SW$/i.test(trimmed),
            };
          }
          if (!item || typeof item !== 'object') return null;
          const name = String(item.name || '').trim();
          if (!name) return null;
          return {
            name,
            codec: normalizeVideoCodecLabel(item.codec, name),
            hardware: Boolean(item.hardware),
          };
        })
        .filter(Boolean)
    : [];

  const enabledList = rawList.filter((item) => !DISABLED_VIDEO_ENCODERS.has(item.name));
  const list = enabledList.length > 0 ? enabledList : rawList;
  const bitrate = Math.max(300, Math.round(Number(requestedBitrateKbps) || 6000));

  const findByName = (candidate) => {
    if (!candidate) return null;
    const upper = candidate.toUpperCase();
    return (
      list.find((item) => item.name === candidate) ||
      list.find((item) => item.name.toUpperCase() === upper) ||
      null
    );
  };

  const pickFromPriority = (priorityNames) => {
    for (const name of priorityNames) {
      const hit = findByName(name);
      if (hit) return hit;
    }
    return null;
  };

  const req = String(requestedName || '').trim();
  const reqUpper = req.toUpperCase();
  let chosen = null;

  // Older profiles store the codec family. Only these automatic choices may
  // cross encoder implementations when a preferred plugin isn't installed.
  const autoH264 = !req || reqUpper === 'AUTO' || reqUpper === 'DEFAULT' || reqUpper === 'H264' || reqUpper === 'AVC';
  const autoHevc = reqUpper === 'HEVC' || reqUpper === 'H265';
  if (autoH264 || autoHevc) {
    chosen =
      (autoHevc && pickFromPriority(HEVC_ENCODER_PRIORITY)) ||
      pickFromPriority(H264_ENCODER_PRIORITY) ||
      list[0];
  } else if (reqUpper === 'SOFTWARE' || reqUpper === 'SOFT' || reqUpper === 'CPU' || reqUpper === 'X264') {
    chosen = pickFromPriority(SOFTWARE_ENCODER_PRIORITY);
  } else if (reqUpper === 'NVENC') {
    chosen = pickFromPriority(['H264_NVENC_EX', 'H264_NVENC', 'HEVC_NVENC_EX', 'HEVC_NVENC']);
  } else if (reqUpper === 'QSV' || reqUpper === 'INTEL') {
    chosen = pickFromPriority(['H264_QSV', 'HEVC_QSV', 'HEVC_QSV_EX']);
  } else if (reqUpper === 'AMF' || reqUpper === 'AMD') {
    chosen = pickFromPriority(['H264_AMF_EX', 'H264_AMF', 'HEVC_AMF_EX', 'HEVC_AMF']);
  } else {
    chosen = findByName(req);
    if (!chosen && !reqUpper.endsWith('_EX') && !DISABLED_VIDEO_ENCODERS.has(`${reqUpper}_EX`)) {
      chosen = findByName(`${req}_EX`);
    }
    if (!chosen && reqUpper.endsWith('_EX')) {
      chosen = findByName(req.slice(0, -3));
    }
  }

  if (!chosen && !autoH264 && !autoHevc) {
    throw new Error(`Video encoder "${req}" is unavailable. Choose another encoder in Settings > Output.`);
  }

  const codecName = chosen ? chosen.name : 'ByteVC0';
  const baseKey = codecName.replace(/_EX$/, '');
  const baseEncodeParam =
    DEFAULT_VIDEO_ENCODER_CONFIGS[codecName] ||
    DEFAULT_VIDEO_ENCODER_CONFIGS[baseKey] ||
    DEFAULT_VIDEO_ENCODER_CONFIGS.ByteVC0;
  const encodeParam =
    codecName === 'ByteVC0' || codecName === 'H264_SW'
      ? { ...baseEncodeParam, preset: selectSoftwareVideoPreset(hwHints) }
      : baseEncodeParam;

  return {
    codecName,
    bitrate,
    codecParamJson: JSON.stringify(encodeParam),
    hardware: chosen ? Boolean(chosen.hardware) : false,
    codec: chosen ? String(chosen.codec || '') : '',
  };
}

function normalizeStartStreamConfig(params = {}, resolvedVideoCodec, resolvedAudioCodec) {
  const rawInput =
    typeof params.streamConfigJson === 'string'
      ? JSON.parse(params.streamConfigJson)
      : params.streamConfig && typeof params.streamConfig === 'object'
        ? params.streamConfig
        : {};

  const streamCfg = JSON.parse(JSON.stringify(rawInput));
  const width = Number(params.width) || 1920;
  const height = Number(params.height) || 1080;
  const isPortrait = height > width;
  const topicType =
    params.isGameTopic !== undefined
      ? params.isGameTopic === false
        ? 0
        : 1
      : streamCfg.topicType === 0
        ? 0
        : 1;

  const videoBitrate =
    Number(params.bitrateKbps) ||
    Number(streamCfg.videoCodec && streamCfg.videoCodec.bitrate) ||
    (resolvedVideoCodec && resolvedVideoCodec.bitrate) ||
    6000;
  const audioBitrate =
    Number(params.audioBitrateKbps) ||
    Number(streamCfg.audioCodec && streamCfg.audioCodec.bitrate) ||
    (resolvedAudioCodec && resolvedAudioCodec.bitrate) ||
    256;

  const videoCodecName =
    (resolvedVideoCodec && resolvedVideoCodec.codecName) ||
    (streamCfg.videoCodec && streamCfg.videoCodec.codecName) ||
    'ByteVC0';
  const videoCodecParamJson =
    (resolvedVideoCodec && resolvedVideoCodec.codecParamJson) ||
    (streamCfg.videoCodec && streamCfg.videoCodec.codecParamJson) ||
    JSON.stringify(
      DEFAULT_VIDEO_ENCODER_CONFIGS[videoCodecName] || DEFAULT_VIDEO_ENCODER_CONFIGS.ByteVC0
    );
  const audioCodecName =
    (resolvedAudioCodec && resolvedAudioCodec.codecName) ||
    (streamCfg.audioCodec && streamCfg.audioCodec.codecName) ||
    'FFMPEG_AAC';

  streamCfg.videoModelId = 0;
  streamCfg.codecId = String(streamCfg.codecId || 'VIDEO_CODEC_ID_0');
  streamCfg.audioTrack = Number(streamCfg.audioTrack) > 0 ? Number(streamCfg.audioTrack) : 1;
  streamCfg.flvMetadataOrientation = isPortrait ? 'vertical' : 'horizontal';
  streamCfg.topicType = topicType;

  streamCfg.videoCodec = {
    codecName: videoCodecName,
    bitrate: Math.max(300, Math.round(videoBitrate)),
    codecParamJson: videoCodecParamJson,
  };

  streamCfg.audioCodec = {
    codecName: audioCodecName,
    bitrate: Math.max(32, Math.round(audioBitrate)),
  };

  // Use ABR_SENSITIVE (2) with a wider 30% minimum bitrate floor so MediaSDK sheds bitrate
  // rapidly during signal dips before TCP/FLV send queues accumulate multi-second delay.
  const floorBitrate = Math.max(400, Math.round(streamCfg.videoCodec.bitrate * 0.3));
  if (!streamCfg.strategy || typeof streamCfg.strategy !== 'object') {
    streamCfg.strategy = {
      strategy: 2, // ABR_SENSITIVE
      minBitrate: floorBitrate,
      offset: 0,
    };
  } else {
    const curStrat = Number(streamCfg.strategy.strategy);
    if (!Number.isFinite(curStrat) || curStrat <= 1) {
      streamCfg.strategy.strategy = 2; // ABR_SENSITIVE
    }
    const curMin = Number(streamCfg.strategy.minBitrate);
    if (!Number.isFinite(curMin) || curMin <= 0 || curMin > floorBitrate) {
      streamCfg.strategy.minBitrate = floorBitrate;
    }
    if (!Number.isFinite(Number(streamCfg.strategy.offset))) {
      streamCfg.strategy.offset = 0;
    }
  }

  if (streamCfg.streamInfo && typeof streamCfg.streamInfo === 'object') {
    if (params.roomId && !streamCfg.streamInfo.cipher) {
      streamCfg.streamInfo.cipher = String(params.roomId);
    }
    if (params.rtpTokenMap && !streamCfg.streamInfo.rtpTokenMap) {
      streamCfg.streamInfo.rtpTokenMap =
        typeof params.rtpTokenMap === 'string'
          ? params.rtpTokenMap
          : JSON.stringify(params.rtpTokenMap);
    }
    // When primary ingest is RTMPQ (QUIC over UDP, type 7) and a TCP RTMP fallback is available,
    // fail over quickly (4s open_timeout, 0 QUIC retries) instead of stalling 25s (10s + 5s + 10s)
    // when an ISP or router drops UDP 443 (`[RTMPQ] quic open failed: -1002`).
    const hasTcpFallback =
      streamCfg.fallbackStreamInfo &&
      typeof streamCfg.fallbackStreamInfo === 'object' &&
      Boolean(streamCfg.fallbackStreamInfo.url);
    if (Number(streamCfg.streamInfo.type) === 7 && hasTcpFallback) {
      streamCfg.streamInfo.reconnectCount = 0;
      streamCfg.streamInfo.reconnectTime = 1;
      let quicCfg = {};
      if (typeof streamCfg.streamInfo.vpaasConfig === 'string' && streamCfg.streamInfo.vpaasConfig.trim()) {
        try {
          const parsed = JSON.parse(streamCfg.streamInfo.vpaasConfig);
          if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
            quicCfg = { ...parsed };
          }
        } catch {
          // Keep default object when upstream vpaasConfig is malformed.
        }
      }
      const curOpenTimeout = Number(quicCfg.open_timeout);
      if (!Number.isFinite(curOpenTimeout) || curOpenTimeout <= 0 || curOpenTimeout > 4000) {
        quicCfg.open_timeout = 4000;
      }
      streamCfg.streamInfo.vpaasConfig = JSON.stringify(quicCfg);
    }
  }

  if (streamCfg.fallbackStreamInfo == null) {
    delete streamCfg.fallbackStreamInfo;
  }
  if (streamCfg.audioSubTrack == null) {
    delete streamCfg.audioSubTrack;
  }

  return streamCfg;
}

function classifyStreamEvent(evt = {}) {
  const action = Number(evt.action) || 0;
  const code = Number(evt.code) || 0;
  const extra = String(evt.extra || '').trim();
  const fallbackType = Number(evt.fallbackType) || 0;
  const actionName = STREAM_OUTPUT_ACTION_NAMES[action] || `ACTION_${action}`;
  const codeName = STREAM_OUTPUT_CODE_NAMES[code] || `CODE_${code}`;
  const detailSuffix = extra ? `: ${extra}` : '';

  if (action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_ENCODE_FAILED) {
    return {
      status: 'error',
      isFatal: true,
      action,
      code,
      actionName,
      codeName,
      errorMessage: `MediaSDK encoder failed (${codeName}${detailSuffix})`,
    };
  }

  if (IMMEDIATE_FATAL_STREAM_CODES.has(code)) {
    return {
      status: 'error',
      isFatal: true,
      action,
      code,
      actionName,
      codeName,
      errorMessage: `MediaSDK stream failed (${codeName}${detailSuffix})`,
    };
  }

  if (CONNECT_FAILURE_STREAM_CODES.has(code)) {
    const isTryingFallback =
      action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_FALLBACK ||
      action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_RECONNECTING ||
      (fallbackType > 0 && action !== STREAM_OUTPUT_ACTION.OUTPUT_ACTION_DISCONNECTED);
    if (isTryingFallback) {
      return {
        status: 'reconnecting',
        isFatal: false,
        action,
        code,
        actionName,
        codeName,
        errorMessage: null,
      };
    }
    return {
      status: 'error',
      isFatal: true,
      action,
      code,
      actionName,
      codeName,
      errorMessage: `MediaSDK ingest connection failed (${codeName}${detailSuffix})`,
    };
  }

  if (
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_CONNECTED ||
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_FIRST_FRAME ||
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_FALLBACK_SUCCESS
  ) {
    return {
      status: 'connected',
      isFatal: false,
      action,
      code,
      actionName,
      codeName,
      errorMessage: null,
    };
  }

  if (action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_DISCONNECTED) {
    if (code !== STREAM_OUTPUT_CODE.OUTPUT_SUCCESS && code !== STREAM_OUTPUT_CODE.OUTPUT_DISCONNECTED) {
      return {
        status: 'error',
        isFatal: true,
        action,
        code,
        actionName,
        codeName,
        errorMessage: `MediaSDK stream disconnected (${codeName}${detailSuffix})`,
      };
    }
    return {
      status: 'disconnected',
      isFatal: false,
      action,
      code,
      actionName,
      codeName,
      errorMessage: null,
    };
  }

  if (
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_CONNECTING ||
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_RECONNECTING ||
    action === STREAM_OUTPUT_ACTION.OUTPUT_ACTION_FALLBACK
  ) {
    return {
      status: 'connecting',
      isFatal: false,
      action,
      code,
      actionName,
      codeName,
      errorMessage: null,
    };
  }

  return {
    status: 'info',
    isFatal: false,
    action,
    code,
    actionName,
    codeName,
    errorMessage: null,
  };
}

const DEFAULT_AUDIO_DEVICE_ID = 'default';

// Provenance: TikTok LIVE Studio 1.41.2 main-bundle.js getAllAppOutputsDevices() + studio-lite self-exclusion
const SELF_AUDIO_EXCLUSION_EXES = new Set([
  'tiktok live studio.exe',
  'mediasdk_server.exe',
  'electron.exe',
  'tiktok-rust-lite.exe',
  'tiktok-studio-lite.exe',
]);

function normalizeExeBasename(rawExe) {
  const s = String(rawExe || '').trim();
  if (!s) return '';
  return s.split(/[\\/]/).pop().trim().toLowerCase();
}

function normalizeHwndKey(rawHwnd) {
  if (rawHwnd === null || rawHwnd === undefined) return '';
  const s = String(rawHwnd).trim();
  if (!s || s === '0' || s === 'null' || s === 'undefined') return '';
  return s;
}

function isDefaultAudioDeviceId(rawId) {
  return String(rawId || '').trim().toLowerCase() === DEFAULT_AUDIO_DEVICE_ID;
}

function parsePositivePid(raw) {
  if (raw === null || raw === undefined) return 0;
  if (typeof raw === 'number') {
    return Number.isFinite(raw) && raw > 0 ? Math.floor(raw) : 0;
  }
  const s = String(raw).trim();
  if (!s) return 0;
  const m = /^(\d+)(?:_app_output)?$/i.exec(s);
  if (!m) return 0;
  const n = Number(m[1]);
  return Number.isSafeInteger(n) && n > 0 ? n : 0;
}

function isSelfStudioWindow(item) {
  if (!item || typeof item !== 'object') return true;
  const title = String(item.titleName || '').trim().toLowerCase();
  if (title.includes('tiktok studio lite') || title.includes('tiktok live studio lite')) {
    return true;
  }
  const exeBase = normalizeExeBasename(item.executeName || item.exePath || item.exe);
  return Boolean(
    exeBase &&
      (exeBase === 'tiktok-rust-lite.exe' ||
        exeBase.startsWith('tiktok-rust-lite.') ||
        exeBase === 'tiktok-studio-lite.exe' ||
        exeBase.startsWith('tiktok-studio-lite.') ||
        exeBase === 'mediasdk_server.exe' ||
        exeBase === 'tiktok live studio.exe')
  );
}

const IGNORED_OS_WINDOW_TITLES = new Set([
  'program manager',
  'default ime',
  'msctfime ui',
  'windows input experience',
  'microsoft text input application',
]);

function isSelfStudioHelperWindow(item) {
  if (!item || typeof item !== 'object') return true;
  const exeBase = normalizeExeBasename(item.executeName || item.exePath || item.exe);
  return exeBase === 'mediasdk_server.exe' || exeBase === 'tiktok live studio.exe';
}

function filterEnumeratedCaptureWindows(items) {
  if (!Array.isArray(items)) return [];
  return items.filter((item) => {
    // The studio's own main window IS a valid Window Capture target;
    // only its helper/engine windows stay hidden.
    if (!item || isSelfStudioHelperWindow(item)) return false;
    const title = String(item.titleName || '').trim();
    if (!title) return false;
    if (IGNORED_OS_WINDOW_TITLES.has(title.toLowerCase())) return false;
    return true;
  });
}

function mergeCaptureWindows(primary, secondary) {
  const out = [];
  const seen = new Set();
  const pushList = (list) => {
    for (const item of filterEnumeratedCaptureWindows(list)) {
      const hwnd = String(item.hwnd || '').trim();
      const key =
        hwnd && hwnd !== '0'
          ? `hwnd:${hwnd}`
          : `name:${normalizeExeBasename(item.executeName || item.exe)}|${String(item.titleName || '')
              .trim()
              .toLowerCase()}`;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(item);
    }
  };
  pushList(primary);
  pushList(secondary);
  return out;
}

function filterEnumeratedAppAudios(devices) {
  if (!Array.isArray(devices)) return [];
  const out = [];
  const seen = new Set();
  for (const item of devices) {
    if (!item || typeof item !== 'object') continue;
    const id = String(item.id || '').trim();
    if (!id || seen.has(id)) continue;
    const exeBase = normalizeExeBasename(item.exe || item.name);
    const nameBase = normalizeExeBasename(item.name);
    if (
      (exeBase && SELF_AUDIO_EXCLUSION_EXES.has(exeBase)) ||
      (nameBase && SELF_AUDIO_EXCLUSION_EXES.has(nameBase))
    ) {
      continue;
    }
    seen.add(id);
    out.push({
      id,
      name: String(item.name || '').trim(),
      exe: String(item.exe || '').trim(),
      deviceTransportType: String(item.deviceTransportType || ''),
    });
  }
  return out;
}

function resolveAudioDeviceForChannel(channel, liveAudio = {}) {
  const ch = channel && typeof channel === 'object' ? channel : {};
  const kind = String(ch.kind || 'mic').trim().toLowerCase();
  const devObj = ch.device && typeof ch.device === 'object' ? ch.device : {};
  const rawId = String(devObj.id || ch.deviceId || '').trim();

  const list =
    kind === 'speaker'
      ? Array.isArray(liveAudio.speakers)
        ? liveAudio.speakers
        : []
      : Array.isArray(liveAudio.microphones)
        ? liveAudio.microphones
        : [];
  const preferredDefault =
    kind === 'speaker' ? liveAudio.defaultOutput || null : liveAudio.defaultInput || null;

  if (isDefaultAudioDeviceId(rawId)) {
    const chosen =
      (preferredDefault && String(preferredDefault.id || '').trim() ? preferredDefault : null) ||
      list.find((d) => d && String(d.id || '').trim()) ||
      null;
    if (!chosen) {
      return { resolved: false, usesDefault: true, device: null, deviceId: '' };
    }
    const resolvedId = String(chosen.id).trim();
    return {
      resolved: true,
      usesDefault: true,
      deviceId: resolvedId,
      device: {
        id: resolvedId,
        name: String(chosen.name || devObj.name || ''),
        deviceTransportType: String(chosen.deviceTransportType || ''),
      },
    };
  }

  if (!rawId) {
    return { resolved: false, usesDefault: false, device: null, deviceId: '' };
  }

  const liveMatch = list.find((d) => d && String(d.id || '').trim() === rawId) || null;
  const resolvedDevice = liveMatch
    ? {
        ...devObj,
        id: rawId,
        name: String(liveMatch.name || devObj.name || ''),
        deviceTransportType: String(
          liveMatch.deviceTransportType || devObj.deviceTransportType || ''
        ),
      }
    : {
        ...devObj,
        id: rawId,
        name: String(devObj.name || ''),
      };

  return {
    resolved: true,
    usesDefault: false,
    deviceId: rawId,
    device: resolvedDevice,
  };
}

function resolveAppAudioTarget(channel, liveContext = {}) {
  const ch = channel && typeof channel === 'object' ? channel : {};
  const target = ch.target && typeof ch.target === 'object' ? ch.target : {};
  const devObj = ch.device && typeof ch.device === 'object' ? ch.device : {};

  const targetPid = parsePositivePid(target.pid) || parsePositivePid(devObj.id);
  const rawExe =
    target.exeName ||
    devObj.exe ||
    (/\.exe$/i.test(String(devObj.name || '').trim()) ? devObj.name : '');
  const targetExe = normalizeExeBasename(rawExe);
  const targetTitle = String(target.windowTitle || '').trim().toLowerCase();
  const fallbackName = String(
    target.exeName || devObj.name || ch.name || (targetPid ? `PID ${targetPid}` : '')
  ).trim();

  const appAudios = Array.isArray(liveContext.appAudios)
    ? liveContext.appAudios.filter((a) => a && parsePositivePid(a.id) > 0)
    : [];
  const allWindows = [
    ...(Array.isArray(liveContext.games) ? liveContext.games : []),
    ...(Array.isArray(liveContext.windows) ? liveContext.windows : []),
  ].filter((w) => w && parsePositivePid(w.pid) > 0);
  const isPidAlive = typeof liveContext.isPidAlive === 'function' ? liveContext.isPidAlive : null;

  const appExeMatches = (entry, wantExe) => {
    if (!wantExe) return true;
    const e1 = normalizeExeBasename(entry.exe);
    const e2 = normalizeExeBasename(entry.name);
    return e1 === wantExe || e2 === wantExe;
  };

  const titleScoreForPid = (pidNum) => {
    if (!targetTitle) return 0;
    let best = 0;
    for (const w of allWindows) {
      if (parsePositivePid(w.pid) !== pidNum) continue;
      const t = String(w.titleName || '').trim().toLowerCase();
      if (!t) continue;
      if (t === targetTitle) return 3;
      if (t.includes(targetTitle) || targetTitle.includes(t)) best = Math.max(best, 2);
    }
    return best;
  };

  const buildResult = (pidNum, name, exe, matchedVia) => {
    const pidStr = String(pidNum);
    const outDev = {
      id: pidStr,
      name: String(name || fallbackName || pidStr),
    };
    if (exe) outDev.exe = String(exe);
    return {
      resolved: true,
      pid: pidStr,
      deviceId: pidStr,
      device: outDev,
      matchedVia,
      reResolved: targetPid > 0 && pidNum !== targetPid,
    };
  };

  // 1. Exact PID in live EnumAppAudio (confirming exe matches when exeName is specified)
  if (targetPid > 0) {
    const exactApp = appAudios.find(
      (a) => parsePositivePid(a.id) === targetPid && appExeMatches(a, targetExe)
    );
    if (exactApp) {
      return buildResult(targetPid, exactApp.name || fallbackName, exactApp.exe || '', 'appAudioPid');
    }
  }

  // 2. Live EnumAppAudio by exeName (handles restarted games with a new PID)
  if (targetExe) {
    const exeApps = appAudios.filter((a) => appExeMatches(a, targetExe));
    if (exeApps.length > 0) {
      let bestApp = exeApps[0];
      if (exeApps.length > 1 && targetTitle) {
        let bestScore = titleScoreForPid(parsePositivePid(bestApp.id));
        for (const cand of exeApps.slice(1)) {
          const sc = titleScoreForPid(parsePositivePid(cand.id));
          if (sc > bestScore) {
            bestScore = sc;
            bestApp = cand;
          }
        }
      }
      return buildResult(
        parsePositivePid(bestApp.id),
        bestApp.name || fallbackName,
        bestApp.exe || '',
        'appAudioExe'
      );
    }
  }

  // 3. Exact PID in live windows/games (for processes that haven't played audio yet)
  if (targetPid > 0) {
    const exactWin = allWindows.find(
      (w) =>
        parsePositivePid(w.pid) === targetPid &&
        (!targetExe || normalizeExeBasename(w.executeName) === targetExe)
    );
    if (exactWin) {
      return buildResult(
        targetPid,
        exactWin.executeName || fallbackName,
        exactWin.executeName || '',
        'windowPid'
      );
    }
  }

  // 4. Live windows/games by exeName (preferring windowTitle match)
  if (targetExe) {
    const exeWins = allWindows.filter((w) => normalizeExeBasename(w.executeName) === targetExe);
    if (exeWins.length > 0) {
      let bestWin = exeWins[0];
      if (targetTitle) {
        const exactTitleWin = exeWins.find(
          (w) => String(w.titleName || '').trim().toLowerCase() === targetTitle
        );
        const partialTitleWin =
          exactTitleWin ||
          exeWins.find((w) => {
            const t = String(w.titleName || '').trim().toLowerCase();
            return t.length >= 3 && (t.includes(targetTitle) || targetTitle.includes(t));
          });
        if (partialTitleWin) bestWin = partialTitleWin;
      }
      return buildResult(
        parsePositivePid(bestWin.pid),
        bestWin.executeName || fallbackName,
        bestWin.executeName || '',
        'windowExe'
      );
    }
  }

  // 5. Live EnumAppAudio by display name when exeName wasn't provided
  const looseName = String(devObj.name || target.windowTitle || '').trim().toLowerCase();
  if (!targetExe && looseName) {
    const byName = appAudios.find((a) => String(a.name || '').trim().toLowerCase() === looseName);
    if (byName) {
      return buildResult(
        parsePositivePid(byName.id),
        byName.name || fallbackName,
        byName.exe || '',
        'appAudioName'
      );
    }
  }

  // 6. Direct PID fallback (e.g. freshly started windowless process playing audio via ProcessLoopback)
  if (targetPid > 0) {
    const alive = isPidAlive ? Boolean(isPidAlive(targetPid)) : true;
    if (alive) {
      return buildResult(targetPid, fallbackName, String(target.exeName || devObj.exe || ''), 'directPid');
    }
  }

  return {
    resolved: false,
    pid: '',
    deviceId: '',
    device: null,
    matchedVia: 'none',
    reResolved: false,
  };
}

function normalizeAudioOptions(ansOption, agcOption) {
  let ans = Number.isFinite(Number(ansOption)) ? Math.round(Number(ansOption)) : 0;
  if (ans === 4) ans = 5; // AUDIO_ANS_OPTION: 0=CLOSE, 1=LOW, 2=MEDIUM, 3=HIGH, 5=AUTO
  if (![0, 1, 2, 3, 5].includes(ans)) ans = 0;

  let agc = Number.isFinite(Number(agcOption)) ? Math.round(Number(agcOption)) : 1;
  if (![0, 1, 2].includes(agc)) agc = 1; // AUDIO_AGC_OPTION: 0=AUTO, 1=CLOSE, 2=OPEN

  return { ansOption: ans, agcOption: agc };
}

// Provenance: TikTok LIVE Studio 1.41.2 main-bundle.js (`imr` + `rve` AUDIO_FILTER_SPEEX_NOISE_SUPPRESS = 1).
// Maps AUDIO_ANS_OPTION to negative dB attenuation for non-Lyrax / fallback WASAPI microphones:
// Off(0)=0 dB, Low(1)=-15 dB, Medium(2)=-30 dB, High(3)=-45 dB, Auto(5)=-30 dB.
function ansOptionToSpeexSuppressDb(ansOption) {
  const { ansOption: ans } = normalizeAudioOptions(ansOption, 1);
  switch (ans) {
    case 1:
      return -15;
    case 2:
    case 5:
      return -30;
    case 3:
      return -45;
    default:
      return 0;
  }
}


function normalizeAudioMonitorType(val) {
  const n = Number(val);
  if (n === 1 || n === 2 || n === 3) return n;
  const s = String(val || '').trim().toLowerCase();
  if (s === 'monitor_only' || s === 'device') return 2; // AUDIO_MONITOR_DEVICE
  if (s === 'monitor_and_output' || s === 'both') return 3; // AUDIO_MONITOR_STREAM_AND_DEVICE
  return 1; // AUDIO_MONITOR_STREAM (Monitor Off / Stream Only)
}

// When a visual source requests AUDIO_MONITOR_STREAM_AND_DEVICE (3 = Stream + PC) while an
// active unmuted Desktop Audio (speaker WASAPI loopback) channel is already capturing the exact
// same Windows output endpoint as MediaSDK's Monitoring Output device, downgrade the MediaSDK
// monitor mask to AUDIO_MONITOR_DEVICE (2 = PC Monitoring Device only). Otherwise Desktop Audio
// re-captures the monitored playback and mixes a second +35ms echoed copy into Stream Track 1.
function resolveEffectiveVisualMonitorType(
  requestedMonitorType,
  monitorDeviceId = '',
  audioChannelEntries = []
) {
  const req = normalizeAudioMonitorType(requestedMonitorType);
  if (req !== 3) return req;
  const monId = String(monitorDeviceId || '').trim().toLowerCase();
  const monIsDefault = !monId || isDefaultAudioDeviceId(monId);
  for (const entry of audioChannelEntries || []) {
    if (!entry || String(entry.kind || '').toLowerCase() !== 'speaker') continue;
    const ch = entry.lastChannel || entry;
    const muted = Boolean(ch.muted);
    const vol = ch.volume !== undefined ? Number(ch.volume) : 1;
    if (muted || !(vol > 0.0005)) continue;
    const devId = String(entry.deviceId || ch.deviceId || '').trim().toLowerCase();
    const sameEndpoint =
      (monId && !monIsDefault && devId && devId === monId) ||
      (monIsDefault && (Boolean(entry.usesDefault) || !devId || isDefaultAudioDeviceId(devId)));
    if (sameEndpoint) {
      return 2; // AUDIO_MONITOR_DEVICE (heard locally once; Desktop Audio feeds the stream once)
    }
  }
  return 3; // AUDIO_MONITOR_STREAM_AND_DEVICE
}

// Verified against ls_audio.AUDIO_AEC_OPTION in mediasdk_proto.json (0=CLOSE, 1=OPEN, 2=AUTO)
function normalizeAecOption(val) {
  if (typeof val === 'boolean') return val ? 1 : 0;
  const n = Number(val);
  if (n === 0 || n === 1 || n === 2) return n;
  const s = String(val || '').trim().toLowerCase();
  if (s === 'open' || s === 'on') return 1;
  if (s === 'auto') return 2;
  return 0;
}

function clampFinite(val, min, max, fallback) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

function buildAudioSettingParam(ch = {}) {
  const param = {
    volume: clampFinite(ch.volume !== undefined ? ch.volume : 1, 0, 2, 1),
    mute: Boolean(ch.muted),
    syncOffset: Math.max(0, Math.min(5000, Math.round(Number(ch.syncOffsetMs) || 0))),
    downMixMono: Boolean(ch.mono),
    // The mixer saves -1..1. MediaSDK uses 0=left, 0.5=center, 1=right.
    balanceing: (clampFinite(ch.balance, -1, 1, 0) + 1) / 2,
    monitorType: normalizeAudioMonitorType(ch.monitorType),
  };
  return param;
}

// Provenance: mediasdk_proto.json ls_audiofilter.AUDIO_FILTER_TYPE & MediaSDK_V2/plugins/*_audio_filter.dll
// Verified against MediaSDK_Server.exe (1.41.2), mediasdk.dll, sami_mdsp_effect_audio_filter.dll, and audioeffect.dll (Jukedeck::MusicDSP v16.0.0).
const AUDIO_FILTER_TYPE = Object.freeze({
  NONE: 0,
  SPEEX_NOISE_SUPPRESS: 1,
  SAMI_NOISE_SUPPRESS: 2,
  SAMI_COMMON_METRICS: 3,
  SAMI_MDSP_EFFECT: 4,
});

const AUDIO_FILTER_KINDS = Object.freeze([
  'noise_suppression',
  'gain',
  'noise_gate',
  'compressor',
  'limiter',
  'equalizer',
  'auto_gain',
  'echo_cancellation',
]);

const DEFAULT_AUDIO_FILTER_NAMES = Object.freeze({
  noise_suppression: 'Noise Suppression',
  gain: 'Gain',
  noise_gate: 'Noise Gate',
  compressor: 'Compressor',
  limiter: 'Limiter',
  equalizer: '3-Band Equalizer',
  auto_gain: 'Auto Gain (AGC)',
  echo_cancellation: 'Echo Cancellation (AEC)',
});

const AUDIO_FILTER_DEFAULTS = Object.freeze({
  noise_suppression: Object.freeze({ method: 'auto', suppressDb: -30 }),
  gain: Object.freeze({ gainDb: 0 }),
  noise_gate: Object.freeze({
    closeThresholdDb: -32,
    openThresholdDb: -26,
    attackMs: 25,
    holdMs: 200,
    releaseMs: 150,
    attenuationDb: -75,
  }),
  compressor: Object.freeze({
    ratio: 4,
    thresholdDb: -18,
    kneeDb: 6,
    attackMs: 6,
    releaseMs: 60,
    outputGainDb: 0,
    autoMakeupGain: false,
  }),
  limiter: Object.freeze({
    thresholdDb: -6,
    inputGainDb: 0,
    releaseMs: 60,
  }),
  equalizer: Object.freeze({
    lowGainDb: 0,
    midGainDb: 0,
    highGainDb: 0,
  }),
  auto_gain: Object.freeze({ mode: 'on' }),
  echo_cancellation: Object.freeze({ mode: 'on' }),
});

function pickFirstDefined(...vals) {
  for (const v of vals) {
    if (v !== undefined && v !== null) return v;
  }
  return undefined;
}

function normalizeAudioFilterKind(rawKind) {
  const s = String(rawKind || '')
    .trim()
    .toLowerCase()
    .replace(/[\s-]+/g, '_');
  switch (s) {
    case 'noise_suppression':
    case 'noisesuppression':
    case 'denoise':
    case 'ans':
    case 'speex':
      return 'noise_suppression';
    case 'gain':
      return 'gain';
    case 'noise_gate':
    case 'noisegate':
    case 'gate':
      return 'noise_gate';
    case 'compressor':
      return 'compressor';
    case 'limiter':
      return 'limiter';
    case 'equalizer':
    case 'equaliser':
    case 'eq':
    case 'eq_3band':
    case 'three_band_eq':
      return 'equalizer';
    case 'auto_gain':
    case 'autogain':
    case 'agc':
      return 'auto_gain';
    case 'echo_cancellation':
    case 'echocancellation':
    case 'aec':
      return 'echo_cancellation';
    default:
      return '';
  }
}

function normalizeNoiseSuppressionMethod(rawMethod) {
  const s = String(rawMethod || '')
    .trim()
    .toLowerCase();
  if (s === 'speex' || s === 'low_cpu') return 'speex';
  if (s === 'ai' || s === 'lyrax' || s === 'rnnoise') return 'ai';
  return 'auto';
}

function normalizeDspToggleMode(rawMode) {
  const s = String(rawMode || '')
    .trim()
    .toLowerCase();
  return s === 'auto' ? 'auto' : 'on';
}

function normalizeAudioFilterConfig(rawFilter, fallbackIndex = 0) {
  if (!rawFilter || typeof rawFilter !== 'object') return null;
  const kind = normalizeAudioFilterKind(rawFilter.kind || rawFilter.type);
  if (!kind) return null;

  const rawId = String(rawFilter.id || '').trim();
  const id = rawId || `flt_${kind}_${fallbackIndex}`;
  const rawName = String(rawFilter.name || '').trim();
  const name = rawName || DEFAULT_AUDIO_FILTER_NAMES[kind] || kind;
  const enabled = rawFilter.enabled === undefined ? true : Boolean(rawFilter.enabled);

  switch (kind) {
    case 'noise_suppression': {
      const method = normalizeNoiseSuppressionMethod(rawFilter.method);
      const rawDb = pickFirstDefined(
        rawFilter.suppressDb,
        rawFilter.suppress_db,
        rawFilter.suppressLevel,
        rawFilter.suppress_level
      );
      const suppressDb = Math.round(clampFinite(rawDb, -60, -1, -30));
      const rawPreset = String(rawFilter.preset || '').trim().toLowerCase();
      const preset = rawPreset === 'auto' || Number(rawFilter.ansOption) === 5 ? 'auto' : '';
      return { id, kind, name, enabled, method, suppressDb, ...(preset ? { preset } : {}) };
    }
    case 'gain': {
      const rawDb = pickFirstDefined(rawFilter.gainDb, rawFilter.gain_db, rawFilter.db);
      return {
        id,
        kind,
        name,
        enabled,
        gainDb: clampFinite(rawDb, -30, 30, 0),
      };
    }
    case 'noise_gate': {
      const openThresholdDb = clampFinite(
        pickFirstDefined(rawFilter.openThresholdDb, rawFilter.open_threshold_db),
        -70,
        0,
        -26
      );
      const rawClose = clampFinite(
        pickFirstDefined(rawFilter.closeThresholdDb, rawFilter.close_threshold_db),
        -70,
        0,
        -32
      );
      const closeThresholdDb = Math.min(openThresholdDb, rawClose);
      return {
        id,
        kind,
        name,
        enabled,
        closeThresholdDb,
        openThresholdDb,
        attackMs: clampFinite(pickFirstDefined(rawFilter.attackMs, rawFilter.attack_ms), 1, 150, 25),
        holdMs: clampFinite(pickFirstDefined(rawFilter.holdMs, rawFilter.hold_ms), 1, 1500, 200),
        releaseMs: clampFinite(
          pickFirstDefined(rawFilter.releaseMs, rawFilter.release_ms),
          1,
          3000,
          150
        ),
        attenuationDb: clampFinite(
          pickFirstDefined(
            rawFilter.attenuationDb,
            rawFilter.attenuation_db,
            rawFilter.noiseFloorDb,
            rawFilter.noise_floor_db
          ),
          -75,
          0,
          -75
        ),
      };
    }
    case 'compressor': {
      const rawAutoMakeup = pickFirstDefined(
        rawFilter.autoMakeupGain,
        rawFilter.auto_makeup_gain
      );
      return {
        id,
        kind,
        name,
        enabled,
        ratio: clampFinite(rawFilter.ratio, 1, 32, 4),
        thresholdDb: clampFinite(
          pickFirstDefined(rawFilter.thresholdDb, rawFilter.threshold_db),
          -60,
          0,
          -18
        ),
        kneeDb: clampFinite(pickFirstDefined(rawFilter.kneeDb, rawFilter.knee_db), 0, 24, 6),
        attackMs: clampFinite(
          pickFirstDefined(rawFilter.attackMs, rawFilter.attack_ms),
          0.1,
          250,
          6
        ),
        releaseMs: clampFinite(
          pickFirstDefined(rawFilter.releaseMs, rawFilter.release_ms),
          1,
          1000,
          60
        ),
        outputGainDb: clampFinite(
          pickFirstDefined(
            rawFilter.outputGainDb,
            rawFilter.output_gain_db,
            rawFilter.makeupGainDb,
            rawFilter.makeup_gain_db
          ),
          -32,
          32,
          0
        ),
        autoMakeupGain: Boolean(rawAutoMakeup),
      };
    }
    case 'limiter': {
      return {
        id,
        kind,
        name,
        enabled,
        thresholdDb: clampFinite(
          pickFirstDefined(
            rawFilter.thresholdDb,
            rawFilter.threshold_db,
            rawFilter.ceilingDb,
            rawFilter.ceiling_db
          ),
          -24,
          0,
          -6
        ),
        inputGainDb: clampFinite(
          pickFirstDefined(rawFilter.inputGainDb, rawFilter.input_gain_db),
          0,
          24,
          0
        ),
        releaseMs: clampFinite(
          pickFirstDefined(rawFilter.releaseMs, rawFilter.release_ms),
          1,
          1000,
          60
        ),
      };
    }
    case 'equalizer': {
      return {
        id,
        kind,
        name,
        enabled,
        lowGainDb: clampFinite(
          pickFirstDefined(rawFilter.lowGainDb, rawFilter.low_gain_db),
          -20,
          20,
          0
        ),
        midGainDb: clampFinite(
          pickFirstDefined(rawFilter.midGainDb, rawFilter.mid_gain_db),
          -20,
          20,
          0
        ),
        highGainDb: clampFinite(
          pickFirstDefined(rawFilter.highGainDb, rawFilter.high_gain_db),
          -20,
          20,
          0
        ),
      };
    }
    case 'auto_gain': {
      return {
        id,
        kind,
        name,
        enabled,
        mode: normalizeDspToggleMode(rawFilter.mode),
      };
    }
    case 'echo_cancellation': {
      return {
        id,
        kind,
        name,
        enabled,
        mode: normalizeDspToggleMode(rawFilter.mode),
      };
    }
    default:
      return null;
  }
}

function normalizeChannelAudioFilters(ch = {}, options = {}) {
  const c = ch && typeof ch === 'object' ? ch : {};
  if (Array.isArray(c.filters)) {
    const out = [];
    const seenIds = new Set();
    for (let i = 0; i < c.filters.length; i += 1) {
      const norm = normalizeAudioFilterConfig(c.filters[i], i);
      if (!norm) continue;
      let uniqueId = norm.id;
      if (seenIds.has(uniqueId)) {
        uniqueId = `${uniqueId}__${i}`;
      }
      seenIds.add(uniqueId);
      out.push(uniqueId === norm.id ? norm : { ...norm, id: uniqueId });
    }
    return out;
  }

  // Backward-compatible synthesis when ch.filters is undefined (legacy ansOption/agcOption/aecOption).
  const effKind = String(options.channelKind || c.kind || 'mic')
    .trim()
    .toLowerCase();
  if (effKind !== 'mic') {
    return [];
  }
  const { ansOption, agcOption } = normalizeAudioOptions(c.ansOption, c.agcOption);
  const aecOption = normalizeAecOption(c.aecOption);
  const legacy = [];
  if (ansOption !== 0) {
    legacy.push({
      id: '__legacy_ans__',
      kind: 'noise_suppression',
      name: DEFAULT_AUDIO_FILTER_NAMES.noise_suppression,
      enabled: true,
      method: 'auto',
      suppressDb: ansOptionToSpeexSuppressDb(ansOption),
      ...(ansOption === 5 ? { preset: 'auto' } : {}),
    });
  }
  if (agcOption !== 1) {
    legacy.push({
      id: '__legacy_agc__',
      kind: 'auto_gain',
      name: DEFAULT_AUDIO_FILTER_NAMES.auto_gain,
      enabled: true,
      mode: agcOption === 0 ? 'auto' : 'on',
    });
  }
  if (aecOption !== 0) {
    legacy.push({
      id: '__legacy_aec__',
      kind: 'echo_cancellation',
      name: DEFAULT_AUDIO_FILTER_NAMES.echo_cancellation,
      enabled: true,
      mode: aecOption === 2 ? 'auto' : 'on',
    });
  }
  return legacy;
}

function suppressDbToLyraxAnsOption(suppressDb, preset = '') {
  if (String(preset || '').trim().toLowerCase() === 'auto') {
    return 5; // AUDIO_ANS_AUTO
  }
  const db = clampFinite(suppressDb, -60, -1, -30);
  if (db >= -20) return 1; // AUDIO_ANS_LOW (~ -15 dB)
  if (db >= -37) return 2; // AUDIO_ANS_MEDIUM (~ -30 dB)
  return 3; // AUDIO_ANS_HIGH (~ -45 dB)
}

function resolveEffectiveLyraxOptions(ch = {}) {
  const c = ch && typeof ch === 'object' ? ch : {};
  if (!Array.isArray(c.filters)) {
    const { ansOption, agcOption } = normalizeAudioOptions(c.ansOption, c.agcOption);
    const aecOption = normalizeAecOption(c.aecOption);
    return {
      ansOption,
      agcOption,
      aecOption,
      lyraxAnsFilterId: ansOption !== 0 ? '__legacy_ans__' : '',
    };
  }

  const filters = normalizeChannelAudioFilters(c, { channelKind: 'mic' });
  let ansOption = 0;
  let agcOption = 1;
  let aecOption = 0;
  let lyraxAnsFilterId = '';

  const enabledLyraxAns = filters.find(
    (f) => f.kind === 'noise_suppression' && f.enabled && f.method !== 'speex'
  );
  if (enabledLyraxAns) {
    lyraxAnsFilterId = enabledLyraxAns.id;
    ansOption = suppressDbToLyraxAnsOption(enabledLyraxAns.suppressDb, enabledLyraxAns.preset);
  } else {
    const dormantLyraxAns = filters.find(
      (f) => f.kind === 'noise_suppression' && f.method !== 'speex'
    );
    if (dormantLyraxAns) {
      lyraxAnsFilterId = dormantLyraxAns.id;
    }
  }

  for (const f of filters) {
    if (!f.enabled) continue;
    if (f.kind === 'auto_gain') {
      agcOption = f.mode === 'auto' ? 0 : 2;
    } else if (f.kind === 'echo_cancellation') {
      aecOption = f.mode === 'auto' ? 2 : 1;
    }
  }

  return { ansOption, agcOption, aecOption, lyraxAnsFilterId };
}

function channelNeedsLyraxDsp(ch = {}) {
  if (!ch || typeof ch !== 'object' || ch.isLyrax === false) return false;
  if (ch.kind !== undefined && String(ch.kind || 'mic').trim().toLowerCase() !== 'mic') {
    return false;
  }
  const { ansOption, agcOption, aecOption } = resolveEffectiveLyraxOptions(ch);
  return ansOption !== 0 || agcOption !== 1 || aecOption !== 0;
}

function channelHasConfiguredLyraxDsp(ch = {}) {
  if (!ch || typeof ch !== 'object' || ch.isLyrax === false) return false;
  if (ch.kind !== undefined && String(ch.kind || 'mic').trim().toLowerCase() !== 'mic') {
    return false;
  }
  if (!Array.isArray(ch.filters)) {
    return channelNeedsLyraxDsp(ch);
  }
  const filters = normalizeChannelAudioFilters(ch, { channelKind: 'mic' });
  return filters.some(
    (f) =>
      f.kind === 'auto_gain' ||
      f.kind === 'echo_cancellation' ||
      (f.kind === 'noise_suppression' && f.method !== 'speex')
  );
}

// Disassembled from audioeffect.dll (Jukedeck::MusicDSP v16.0.0) plainToNormalised curves (RVA 0x5721e0..0x572530):
function linNormMdsp(val, min, max) {
  const t = Math.max(0, Math.min(1, (Number(val) - min) / (max - min)));
  return Number(t.toFixed(7));
}

function skewNormMdsp(val, min, max, skew) {
  const t = Math.max(0, Math.min(1, (Number(val) - min) / (max - min)));
  return Number(Math.pow(t, 1 / skew).toFixed(7));
}

function buildSingleNodeMdspGraph(processorName, hasSidechainBus, parameters) {
  const inputs = [{ audio_channels_layout: 'Stereo', is_active: true }];
  if (hasSidechainBus) {
    inputs.push({ audio_channels_layout: 'Stereo', is_active: false });
  }
  return {
    connections: null,
    node_id: 'processor_graph',
    node_type: 'graph_container_node',
    nodes: [
      {
        node_id: 'fx',
        node_type: 'processor_node',
        processor_audio_buses_configuration: {
          inputs,
          outputs: [{ audio_channels_layout: 'Stereo', is_active: true }],
        },
        processor_name: processorName,
        processor_state: {
          parameters,
          version: '16.0.0',
        },
        version: '16.0.0',
      },
    ],
    ports: [
      {
        internal_node_id: 'fx',
        internal_node_port_index: 0,
        port_direction: 'input',
        port_index: 0,
        port_type: 'audio',
      },
      {
        internal_node_id: 'fx',
        internal_node_port_index: 0,
        port_direction: 'input',
        port_index: 0,
        port_type: 'parameter_change',
      },
      {
        internal_node_id: 'fx',
        internal_node_port_index: 0,
        port_direction: 'output',
        port_index: 0,
        port_type: 'audio',
      },
    ],
    version: '16.0.0',
  };
}

const MDSP_GRAPH_SPECS = Object.freeze({
  gain: Object.freeze({
    fileName: 'mdsp_gain.json',
    processorName: 'Gain',
    hasSidechainBus: false,
    parameters: Object.freeze({ 'Gain dB': 0.0 }),
  }),
  noise_gate: Object.freeze({
    fileName: 'mdsp_gate.json',
    processorName: 'Gate',
    hasSidechainBus: true,
    parameters: Object.freeze({
      'Attack Time ms': 25.0,
      'Hold Time ms': 200.0,
      'Hysteresis dB': 6.0,
      'Look Ahead': '1.5 ms',
      'Noise Floor dB': -75.0,
      'Release Time ms': 150.0,
      'Threshold dB': -26.0,
      'Use External Sidechain': false,
    }),
  }),
  compressor: Object.freeze({
    fileName: 'mdsp_compressor.json',
    processorName: 'Compressor',
    hasSidechainBus: true,
    parameters: Object.freeze({
      Attack: 6.0,
      'Auto Makeup Gain': false,
      Bypass: false,
      'Knee dB': 6.0,
      Lookahead: 0.0,
      'Output Gain dB': 0.0,
      Ratio: 4.0,
      Release: 60.0,
      'Sidechain Audition': false,
      'Sidechain Filter Cutoff Frequency': 1000.0,
      'Sidechain Filter Enabled': false,
      'Sidechain Filter Mode': 'LowPass',
      'Sidechain Filter Resonance': 1.0,
      'Threshold dB': -18.0,
      'Use External Sidechain': false,
    }),
  }),
  limiter: Object.freeze({
    fileName: 'mdsp_limiter.json',
    processorName: 'Limiter',
    hasSidechainBus: false,
    parameters: Object.freeze({
      'Audition Unity Gain': false,
      Bypass: false,
      'Ceiling dB': -6.0,
      'Input Gain dB': 0.0,
      Lookahead: 0.0,
      Release: 60.0,
    }),
  }),
  equalizer: Object.freeze({
    fileName: 'mdsp_equalizer.json',
    processorName: 'Equaliser',
    hasSidechainBus: false,
    parameters: Object.freeze({
      'Filter 1 Bypass': false,
      'Filter 1 Freq': 100.0,
      'Filter 1 Gain dB': 0.0,
      'Filter 1 Mode': 'LowShelf',
      'Filter 1 Q': 0.70710678,
      'Filter 2 Bypass': false,
      'Filter 2 Freq': 1000.0,
      'Filter 2 Gain dB': 0.0,
      'Filter 2 Mode': 'Bell',
      'Filter 2 Q': 1.0,
      'Filter 3 Bypass': false,
      'Filter 3 Freq': 8000.0,
      'Filter 3 Gain dB': 0.0,
      'Filter 3 Mode': 'HighShelf',
      'Filter 3 Q': 0.70710678,
      'Filter 4 Bypass': true,
      'Filter 4 Freq': 500.0,
      'Filter 4 Gain dB': 0.0,
      'Filter 4 Mode': 'Bell',
      'Filter 4 Q': 1.0,
      'Filter 5 Bypass': true,
      'Filter 5 Freq': 1000.0,
      'Filter 5 Gain dB': 0.0,
      'Filter 5 Mode': 'Bell',
      'Filter 5 Q': 1.0,
      'Filter 6 Bypass': true,
      'Filter 6 Freq': 2000.0,
      'Filter 6 Gain dB': 0.0,
      'Filter 6 Mode': 'Bell',
      'Filter 6 Q': 1.0,
      'Filter 7 Bypass': true,
      'Filter 7 Freq': 4000.0,
      'Filter 7 Gain dB': 0.0,
      'Filter 7 Mode': 'Bell',
      'Filter 7 Q': 1.0,
      'Filter 8 Bypass': true,
      'Filter 8 Freq': 8000.0,
      'Filter 8 Gain dB': 0.0,
      'Filter 8 Mode': 'Bell',
      'Filter 8 Q': 1.0,
      'Gain dB': 0.0,
    }),
  }),
});

function buildMdspGraphObject(processorKey) {
  const spec = MDSP_GRAPH_SPECS[processorKey];
  if (!spec) {
    throw new Error(`Unsupported MDSP processor key: ${processorKey}`);
  }
  return buildSingleNodeMdspGraph(spec.processorName, spec.hasSidechainBus, {
    ...spec.parameters,
  });
}

function buildMdspGraphJson(processorKey) {
  return JSON.stringify(buildMdspGraphObject(processorKey));
}

function resolveDefaultMdspGraphDir(customDir) {
  const explicit = String(customDir || process.env.TTL_MDSP_GRAPH_DIR || '').trim();
  if (explicit) return explicit;
  const userData = String(process.env.TTL_USERDATA_DIR || '').trim();
  if (userData) return path.join(userData, 'mdsp_graphs_v1');
  return path.join(os.tmpdir(), 'tiktok-studio-lite-mdsp-v1');
}

const mdspGraphFileCache = new Map();

function ensureMdspGraphFile(processorKey, customDir) {
  const spec = MDSP_GRAPH_SPECS[processorKey];
  if (!spec) {
    throw new Error(`Unsupported MDSP processor key: ${processorKey}`);
  }
  const dir = resolveDefaultMdspGraphDir(customDir);
  const targetPath = path.join(dir, spec.fileName);
  if (mdspGraphFileCache.get(targetPath) && fs.existsSync(targetPath)) {
    return targetPath;
  }
  fs.mkdirSync(dir, { recursive: true });
  const jsonText = buildMdspGraphJson(processorKey);
  let needsWrite = true;
  try {
    const st = fs.statSync(targetPath);
    if (st.isFile() && st.size === Buffer.byteLength(jsonText, 'utf8')) {
      needsWrite = false;
    }
  } catch {}
  if (needsWrite) {
    const tmpPath = `${targetPath}.${process.pid}.tmp`;
    try {
      fs.writeFileSync(tmpPath, jsonText, 'utf8');
      fs.renameSync(tmpPath, targetPath);
    } catch {
      try {
        fs.unlinkSync(tmpPath);
      } catch {}
      fs.writeFileSync(targetPath, jsonText, 'utf8');
    }
  }
  mdspGraphFileCache.set(targetPath, true);
  return targetPath;
}

function ensureMdspGraphFiles(customDir) {
  const out = {};
  for (const key of Object.keys(MDSP_GRAPH_SPECS)) {
    out[key] = ensureMdspGraphFile(key, customDir);
  }
  return out;
}

// SAMIMdspEffectFilter::Init (sami_mdsp_effect_audio_filter.dll RVA 0x10e7e & 0x11776) requires
// mdspParam to be a NON-EMPTY JSON array of { portIndex: 0, parameterIndex, value } objects.
function buildMdspParamArray(filter) {
  switch (filter.kind) {
    case 'gain':
      return [
        {
          portIndex: 0,
          parameterIndex: 0,
          value: skewNormMdsp(filter.gainDb, -70.0, 35.0, 0.5),
        },
      ];
    case 'noise_gate': {
      const hysteresisDb = clampFinite(
        filter.openThresholdDb - filter.closeThresholdDb,
        0.0,
        24.0,
        6.0
      );
      return [
        { portIndex: 0, parameterIndex: 0, value: linNormMdsp(filter.openThresholdDb, -70.0, 6.0) },
        { portIndex: 0, parameterIndex: 1, value: linNormMdsp(hysteresisDb, 0.0, 24.0) },
        { portIndex: 0, parameterIndex: 2, value: linNormMdsp(filter.attackMs, 0.02, 150.0) },
        { portIndex: 0, parameterIndex: 3, value: linNormMdsp(filter.holdMs, 1.0, 1500.0) },
        { portIndex: 0, parameterIndex: 4, value: linNormMdsp(filter.releaseMs, 0.1, 3000.0) },
        { portIndex: 0, parameterIndex: 5, value: linNormMdsp(filter.attenuationDb, -75.0, 0.0) },
      ];
    }
    case 'compressor':
      return [
        { portIndex: 0, parameterIndex: 0, value: 0 },
        { portIndex: 0, parameterIndex: 1, value: skewNormMdsp(filter.ratio, 1.0, 40.0, 2.5) },
        {
          portIndex: 0,
          parameterIndex: 2,
          value: skewNormMdsp(filter.thresholdDb, -70.0, 0.0, 0.5),
        },
        { portIndex: 0, parameterIndex: 3, value: skewNormMdsp(filter.kneeDb, 0.0, 70.0, 2.0) },
        {
          portIndex: 0,
          parameterIndex: 4,
          value: skewNormMdsp(filter.attackMs, 0.005, 250.0, 2.0),
        },
        {
          portIndex: 0,
          parameterIndex: 5,
          value: skewNormMdsp(filter.releaseMs, 1.0, 2500.0, 3.0),
        },
        { portIndex: 0, parameterIndex: 6, value: filter.autoMakeupGain ? 1 : 0 },
        { portIndex: 0, parameterIndex: 7, value: linNormMdsp(filter.outputGainDb, -35.0, 35.0) },
      ];
    case 'limiter':
      return [
        { portIndex: 0, parameterIndex: 0, value: 0 },
        { portIndex: 0, parameterIndex: 1, value: linNormMdsp(filter.inputGainDb, 0.0, 24.0) },
        {
          portIndex: 0,
          parameterIndex: 2,
          value: skewNormMdsp(filter.thresholdDb, -24.0, 0.0, 0.75),
        },
        {
          portIndex: 0,
          parameterIndex: 3,
          value: skewNormMdsp(filter.releaseMs, 1.0, 3000.0, 3.0),
        },
      ];
    case 'equalizer':
      return [
        { portIndex: 0, parameterIndex: 4, value: linNormMdsp(filter.lowGainDb, -20.0, 20.0) },
        { portIndex: 0, parameterIndex: 9, value: linNormMdsp(filter.midGainDb, -20.0, 20.0) },
        { portIndex: 0, parameterIndex: 14, value: linNormMdsp(filter.highGainDb, -20.0, 20.0) },
      ];
    default:
      throw new Error(`Unsupported MDSP filter kind: ${filter.kind}`);
  }
}

function buildMdspParamJson(filter) {
  return JSON.stringify(buildMdspParamArray(filter));
}

function buildNativeAudioFilterPlan(ch = {}, options = {}) {
  const c = ch && typeof ch === 'object' ? ch : {};
  const effKind = String(options.kind || c.kind || 'mic')
    .trim()
    .toLowerCase();
  const useLyrax = effKind === 'mic' && Boolean(options.isLyrax);
  const lyrax = resolveEffectiveLyraxOptions(c);
  const normalizedFilters = normalizeChannelAudioFilters(c, { channelKind: effKind });

  const nativeFilters = [];
  for (const filter of normalizedFilters) {
    if (filter.kind === 'auto_gain' || filter.kind === 'echo_cancellation') {
      continue;
    }
    if (filter.kind === 'noise_suppression') {
      if (useLyrax && filter.method !== 'speex' && filter.id === lyrax.lyraxAnsFilterId) {
        continue;
      }
      const audioFilter = {
        enable: Boolean(filter.enabled),
        speexNoiseSuppressFilter: {
          suppressLevel: filter.suppressDb,
        },
      };
      nativeFilters.push({
        clientFilterId: filter.id,
        kind: filter.kind,
        filterType: AUDIO_FILTER_TYPE.SPEEX_NOISE_SUPPRESS,
        processorKey: 'speex',
        createAudioFilter: audioFilter,
        updateAudioFilter: audioFilter,
        payloadJson: JSON.stringify(audioFilter),
      });
      continue;
    }
    if (MDSP_GRAPH_SPECS[filter.kind]) {
      const modelFile = ensureMdspGraphFile(filter.kind, options.mdspGraphDir);
      const mdspParam = buildMdspParamJson(filter);
      const enable = Boolean(filter.enabled);
      const createAudioFilter = {
        enable,
        samiMdspEffectFilter: {
          modelFile,
          resFilePath: '',
          mdspParam,
        },
      };
      const updateAudioFilter = {
        enable,
        samiMdspEffectFilter: {
          mdspParam,
        },
      };
      nativeFilters.push({
        clientFilterId: filter.id,
        kind: filter.kind,
        filterType: AUDIO_FILTER_TYPE.SAMI_MDSP_EFFECT,
        processorKey: filter.kind,
        createAudioFilter,
        updateAudioFilter,
        payloadJson: JSON.stringify(updateAudioFilter),
      });
    }
  }

  return {
    lyraxOptions: {
      ansOption: lyrax.ansOption,
      agcOption: lyrax.agcOption,
      aecOption: lyrax.aecOption,
    },
    normalizedFilters,
    nativeFilters,
  };
}

// Verified against ls_fav.CreateParam in mediasdk_proto.json & 26898.5f49eb22.js

function buildRecordStreamConfig({
  streamId,
  outputPath,
  width = 1920,
  height = 1080,
  bitrateKbps = 8000,
  audioBitrateKbps = 256,
  preferredVideoCodec = '',
  preferredAudioCodec = '',
  availableVideoEncoders = [],
  availableAudioEncoders = [],
  hwHints = {},
} = {}) {
  const cleanPath = String(outputPath || '').trim();
  if (!cleanPath) {
    throw new Error('Recording output path is required');
  }
  const vBitrate = Math.max(1500, Math.min(50000, Math.round(Number(bitrateKbps) || 8000)));
  const aBitrate = Math.max(64, Math.min(320, Math.round(Number(audioBitrateKbps) || 256)));
  const resolvedVideo = resolveVideoEncoder(
    availableVideoEncoders,
    preferredVideoCodec,
    vBitrate,
    hwHints
  );
  const resolvedAudio = resolveAudioEncoder(availableAudioEncoders, preferredAudioCodec, aBitrate);
  const sid = String(streamId || `rec_${Date.now()}`);
  return {
    streamConfig: {
      videoModelId: 0,
      streamId: sid,
      streamInfo: {
        type: 2, // STREAM_RECORD_FFMPEG
        url: cleanPath,
      },
      codecId: 'VIDEO_CODEC_ID_0',
      audioTrack: 1, // AUDIO_TRACK_0
      videoCodec: {
        codecName: resolvedVideo.codecName,
        bitrate: vBitrate,
        codecParamJson: resolvedVideo.codecParamJson || '',
      },
      audioCodec: {
        codecName: resolvedAudio.codecName,
        bitrate: aBitrate,
      },
      strategy: {
        strategy: 1, // ABR_COMMON
        minBitrate: Math.max(1000, Math.round(vBitrate * 0.5)),
        offset: 0,
      },
    },
    resolvedVideo,
    resolvedAudio,
    width: Math.max(16, Math.round(Number(width) || 1920)),
    height: Math.max(16, Math.round(Number(height) || 1080)),
  };
}

// Verified against ls_canvasfilter.TransitionFilter in mediasdk_proto.json

function detectDefaultAudioChanges(channelEntries, defaultMicDevice, defaultSpeakerDevice) {
  const changes = [];
  const micId =
    defaultMicDevice && defaultMicDevice.id ? String(defaultMicDevice.id).trim() : '';
  const spkId =
    defaultSpeakerDevice && defaultSpeakerDevice.id
      ? String(defaultSpeakerDevice.id).trim()
      : '';

  for (const [clientAid, entry] of channelEntries || []) {
    if (!entry || !entry.usesDefault) continue;
    const kind = String(entry.kind || '').toLowerCase();
    if (kind === 'mic' && micId && String(entry.deviceId || '') !== micId) {
      changes.push({ clientAid, kind: 'mic', newDevice: defaultMicDevice, newDeviceId: micId });
    } else if (kind === 'speaker' && spkId && String(entry.deviceId || '') !== spkId) {
      changes.push({
        clientAid,
        kind: 'speaker',
        newDevice: defaultSpeakerDevice,
        newDeviceId: spkId,
      });
    }
  }
  return changes;
}

// Verified against TikTok LIVE Studio 1.41.2 MediaSDK_Server.exe x64 disassembly + mediasdk_proto.json:
// - ls_config.GetPerformance (RVA 0x42C4B0 -> PerformanceInfo):
//   cpuGlobalUtilization (RVA 0x2750C7 + 0x275E20, PDH \Processor Information(_Total)\% Processor Utility),
//   cpuGlobalUsage (RVA 0x275186 + 0x275E20, PDH \Processor(_Total)\% Processor Time),
//   cpuUsage (RVA 0x275B60..0x275C33, MediaSDK_Server.exe process CPU %),
//   memoryUsage (RVA 0x181564..0x1815BA, GlobalMemoryStatusEx physical RAM used %),
//   sdkMemoryUsage (RVA 0x181656..0x1816AF, MediaSDK_Server.exe private working set % of total RAM)
//   are ALL already 0..100 float percentages (e.g. idle cpuUsage = 0.23 means 0.23%, NOT 23%).
// - ls_config.GetDeviceInfo (RVA 0x42C230 -> VideoAdapterInfo[]):
//   gpu_3dTotal (RVA 0x276860..0x276927, system-wide 3D engine utilization 0..100 uint64) and
//   gpu_3dUsage (RVA 0x276A40..0x276B42, MediaSDK_Server.exe 3D engine utilization 0..100 uint64)
//   are BOTH already 0..100 integer percentages (decoded as decimal strings by protobufjs longs:String);
//   isEncodeActive (RVA 0x42C3B4) marks the primary high-performance DXGI adapter.
function normalizeMediaSdkPerf(rawPerf, rawDeviceInfo) {
  const base = rawPerf && typeof rawPerf === 'object' && !Array.isArray(rawPerf) ? rawPerf : {};

  const roundPerfPercent = (val) => {
    const num = Number(val);
    if (!Number.isFinite(num) || num <= 0) return 0;
    const clamped = Math.min(100, Math.max(0, num));
    return Math.round(clamped * 10) / 10;
  };

  const directPerfRate = (obj, key) => {
    if (!obj || !Object.prototype.hasOwnProperty.call(obj, key)) return null;
    const val = obj[key];
    if (typeof val !== 'number' || !Number.isFinite(val)) return null;
    return Math.min(100, Math.max(0, val));
  };

  const firstPositivePerfPercent = (candidates) => {
    for (const val of candidates) {
      const num = Number(val);
      if (Number.isFinite(num) && num > 0) {
        return roundPerfPercent(num);
      }
    }
    return 0;
  };

  const adapterGpuRate = (dev) => {
    if (!dev || typeof dev !== 'object') return 0;
    return Math.max(roundPerfPercent(dev.gpu_3dTotal), roundPerfPercent(dev.gpu_3dUsage));
  };

  const info =
    base.info && typeof base.info === 'object' && !Array.isArray(base.info) ? base.info : null;
  const computedCpuRate = info
    ? firstPositivePerfPercent([info.cpuGlobalUtilization, info.cpuGlobalUsage, info.cpuUsage])
    : 0;
  const computedMemRate = info
    ? firstPositivePerfPercent([info.memoryUsage, info.sdkMemoryUsage])
    : 0;

  let computedGpuRate = 0;
  const devices =
    rawDeviceInfo && Array.isArray(rawDeviceInfo.devices) ? rawDeviceInfo.devices : [];
  if (devices.length > 0) {
    const activeAdapter = devices.find((d) => d && d.isEncodeActive === true) || devices[0];
    const activeRate = adapterGpuRate(activeAdapter);
    if (activeRate > 0) {
      computedGpuRate = activeRate;
    } else {
      for (const dev of devices) {
        const rate = adapterGpuRate(dev);
        if (rate > computedGpuRate) computedGpuRate = rate;
      }
    }
  }

  const directCpu = directPerfRate(base, 'cpuRate');
  const directMem = directPerfRate(base, 'memRate');
  const directGpu = directPerfRate(base, 'gpuRate');

  const normalized = {
    ...base,
    cpuRate: directCpu !== null ? directCpu : computedCpuRate,
    memRate: directMem !== null ? directMem : computedMemRate,
    gpuRate: directGpu !== null ? directGpu : computedGpuRate,
  };
  if (Object.prototype.hasOwnProperty.call(base, 'info')) {
    normalized.info = base.info;
  }
  return normalized;
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/17507.154fdf0e.js, 97933.e38cb75f.js,
// 28732.2638f707.js, 40693.87793bf9.js, async/97291.67755e8f.js, async/8504.a255e9e0.js

module.exports = {
  BLOAT_EXCLUSIONS,
  PROTO_TO_OBJECT_OPTS,
  DEFAULT_VIDEO_ENCODER_CONFIGS,
  H264_ENCODER_PRIORITY,
  HEVC_ENCODER_PRIORITY,
  STREAM_OUTPUT_ACTION,
  STREAM_OUTPUT_CODE,
  DEFAULT_AUDIO_DEVICE_ID,
  isDefaultAudioDeviceId,
  normalizeExeBasename,
  normalizeHwndKey,
  parsePositivePid,
  isSelfStudioWindow,
  isSelfStudioHelperWindow,
  filterEnumeratedCaptureWindows,
  mergeCaptureWindows,
  filterEnumeratedAppAudios,
  resolveAudioDeviceForChannel,
  detectDefaultAudioChanges,
  normalizeMediaSdkPerf,
  resolveAppAudioTarget,
  normalizeEnumeratedAudioEncoders,
  normalizeVideoCodecLabel,
  resolveAudioEncoder,
  selectSoftwareVideoPreset,
  resolveVideoEncoder,
  normalizeStartStreamConfig,
  classifyStreamEvent,
  normalizeAudioOptions,
  ansOptionToSpeexSuppressDb,
  normalizeAudioMonitorType,
  resolveEffectiveVisualMonitorType,
  normalizeAecOption,
  clampFinite,
  buildAudioSettingParam,
  AUDIO_FILTER_TYPE,
  AUDIO_FILTER_KINDS,
  AUDIO_FILTER_DEFAULTS,
  normalizeAudioFilterKind,
  normalizeAudioFilterConfig,
  normalizeChannelAudioFilters,
  suppressDbToLyraxAnsOption,
  resolveEffectiveLyraxOptions,
  channelNeedsLyraxDsp,
  channelHasConfiguredLyraxDsp,
  linNormMdsp,
  skewNormMdsp,
  buildMdspGraphObject,
  buildMdspGraphJson,
  ensureMdspGraphFile,
  ensureMdspGraphFiles,
  buildMdspParamArray,
  buildMdspParamJson,
  buildNativeAudioFilterPlan,
  buildRecordStreamConfig,
};
