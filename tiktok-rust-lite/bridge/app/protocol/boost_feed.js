'use strict';

const zlib = require('node:zlib');
const protobuf = require('protobufjs');
const { PROTO_TO_OBJECT_OPTS } = require('./stream_audio.js');
const { validateTikTokAppealUrl } = require('./ipc_browser.js');

function sanitizePositiveTopicId(raw) {
  if (raw === undefined || raw === null) return '';
  const s = String(raw).trim();
  return /^[1-9]\d{0,18}$/.test(s) ? s : '';
}

function sanitizeGameTagId(raw, allowOtherGame = false) {
  if (raw === undefined || raw === null) return '';
  const s = String(raw).trim();
  if (allowOtherGame && s === '-1') return '-1';
  return /^[1-9]\d{0,18}$/.test(s) ? s : '';
}

function parseHashtagListResponse(rawResponse) {
  const root = rawResponse && typeof rawResponse === 'object' ? rawResponse : {};
  const data = root.data && typeof root.data === 'object' ? root.data : root;

  const topics =
    (Array.isArray(data.live_studio_hashtag) && data.live_studio_hashtag) ||
    (Array.isArray(data.third_party_hashtag) && data.third_party_hashtag) ||
    (Array.isArray(data.hashtag) && data.hashtag) ||
    [];

  const nonGameTopics = [];
  const seenNonGame = new Set();
  for (const t of topics) {
    if (!t || typeof t !== 'object') continue;
    const first = t.first_topic && typeof t.first_topic === 'object' ? t.first_topic : null;
    const id = sanitizePositiveTopicId(t.id !== undefined && t.id !== null ? t.id : first && first.id);
    if (!id || id === '5' || seenNonGame.has(id)) continue;
    const name = pickNonEmptyString(
      t.title,
      t.show_name,
      t.full_name,
      t.short_name,
      t.name,
      first && first.title,
      first && first.show_name,
      first && first.full_name,
      first && first.short_name,
      first && first.name
    );
    if (!name) continue;
    seenNonGame.add(id);
    nonGameTopics.push({ id, name });
  }

  let rawList = [];
  if (Array.isArray(data.game_tag_list) && data.game_tag_list.length > 0) {
    rawList = data.game_tag_list;
  } else if (Array.isArray(data.game_tags) && data.game_tags.length > 0) {
    rawList = data.game_tags;
  } else if (Array.isArray(data.tags) && data.tags.length > 0) {
    rawList = data.tags;
  } else {
    const gamingTopic = topics.find(
      (t) => t && (Number(t.id) === 5 || Number(t.first_topic && t.first_topic.id) === 5)
    );
    if (gamingTopic && Array.isArray(gamingTopic.second_topic)) {
      rawList = gamingTopic.second_topic;
    } else if (gamingTopic && Array.isArray(gamingTopic.game_tag_list)) {
      rawList = gamingTopic.game_tag_list;
    }
  }

  const tags = [];
  const seen = new Set();
  let positiveOtherId = '';
  let hasMinusOneOther = false;
  for (const item of rawList) {
    if (!item || typeof item !== 'object') continue;
    const rawId = sanitizeGameTagId(item.id, true);
    if (!rawId) continue;
    const name = String(
      item.show_name || item.full_name || item.short_name || item.name || item.title || ''
    ).trim();
    if (!name) continue;
    if (seen.has(rawId)) continue;
    seen.add(rawId);
    tags.push({ id: rawId, name });
    if (rawId === '-1') {
      hasMinusOneOther = true;
    } else if (!positiveOtherId && /^others?(?:\s+(?:games?|gaming))?$/i.test(name)) {
      positiveOtherId = rawId;
    }
  }

  const defaultNonGameHashtagId = nonGameTopics.length > 0 ? nonGameTopics[0].id : '';
  const otherGameTagId = positiveOtherId || (hasMinusOneOther ? '-1' : '-1');

  return {
    tags,
    nonGameTopics,
    defaultNonGameHashtagId,
    otherGameTagId,
  };
}

function parseGameTagsResponse(rawResponse) {
  const { tags } = parseHashtagListResponse(rawResponse);
  return { tags };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/async/30186.09d686bd.js getCreateRoomParams (H)
// Gaming hashtag id = 5; fallback game_tag_id = -1 ("Other Game") when Gaming is selected without a specific tag.
function buildCreateRoomTopicParams(params = {}, createInfo = null, hashtagCatalog = null) {
  const p = params && typeof params === 'object' ? params : {};
  const ci = createInfo && typeof createInfo === 'object' ? createInfo : null;
  const cat = hashtagCatalog && typeof hashtagCatalog === 'object' ? hashtagCatalog : null;

  const rawExplicitGameTag =
    p.gameTagId !== undefined && p.gameTagId !== null ? String(p.gameTagId).trim() : '';
  const explicitOtherGame = rawExplicitGameTag === '-1';
  const explicitHashtag = sanitizePositiveTopicId(p.hashtagId);
  const explicitGameTag = sanitizePositiveTopicId(p.gameTagId);
  const ciHashtag = sanitizePositiveTopicId(ci && ci.hashtag && ci.hashtag.id);
  const ciGameTag =
    sanitizePositiveTopicId(ci && ci.game_tag && ci.game_tag.id) ||
    sanitizePositiveTopicId(ci && ci.hashtag && ci.hashtag.game_tag && ci.hashtag.game_tag.id);
  const catDefaultNonGame =
    sanitizePositiveTopicId(cat && cat.defaultNonGameHashtagId) ||
    (cat && Array.isArray(cat.nonGameTopics) && cat.nonGameTopics.length > 0
      ? sanitizePositiveTopicId(cat.nonGameTopics[0] && cat.nonGameTopics[0].id)
      : '');
  const catOtherGameTag = sanitizeGameTagId(cat && cat.otherGameTagId, true) || '-1';

  if (p.isGameTopic === false) {
    let hashtagId = '0';
    if (explicitHashtag && explicitHashtag !== '5') {
      hashtagId = explicitHashtag;
    } else if (ciHashtag && ciHashtag !== '5') {
      hashtagId = ciHashtag;
    } else if (catDefaultNonGame && catDefaultNonGame !== '5') {
      hashtagId = catDefaultNonGame;
    }
    return { hashtagId, gameTagId: '0' };
  }

  if (
    p.isGameTopic !== true &&
    !explicitGameTag &&
    !explicitOtherGame &&
    explicitHashtag &&
    explicitHashtag !== '5'
  ) {
    return { hashtagId: explicitHashtag, gameTagId: '0' };
  }

  const hashtagId = '5';
  const gameTagId =
    explicitGameTag || (explicitOtherGame ? catOtherGameTag : ciGameTag || catOtherGameTag);
  return { hashtagId, gameTagId };
}

function cleanSingleRoomTitle(raw) {
  if (raw === undefined || raw === null) return '';
  const cleaned = String(raw)
    .replace(/[\r\n\t]+/g, ' ')
    .replace(/[\x00-\x1F\x7F]+/g, '')
    .replace(/\s+/gu, ' ')
    .trim();
  if (!cleaned) return '';
  return Array.from(cleaned).slice(0, 32).join('').trim();
}

function sanitizeCreateRoomTitle(rawTitle, createInfoTitle = '') {
  return cleanSingleRoomTitle(rawTitle) || cleanSingleRoomTitle(createInfoTitle) || 'Live Streaming';
}

function cleanCoverUriCandidate(raw) {
  if (raw === undefined || raw === null) return '';
  const cleaned = String(raw).replace(/[\x00-\x1F\x7F]+/g, '').trim();
  if (!cleaned || cleaned === 'null' || cleaned === 'undefined') return '';
  return cleaned;
}

function resolveCreateRoomCoverInfo(params = {}, createInfo = null, liveInfo = null) {
  const p = params && typeof params === 'object' ? params : {};
  const ci = createInfo && typeof createInfo === 'object' ? createInfo : null;
  const liRoot = liveInfo && typeof liveInfo === 'object' ? liveInfo : null;
  const li = liRoot && liRoot.data && typeof liRoot.data === 'object' ? liRoot.data : liRoot;

  const explicit =
    cleanCoverUriCandidate(p.coverUri) ||
    cleanCoverUriCandidate(p.cover_uri);
  if (explicit) return { coverUri: explicit, coverSource: 'explicit' };

  const fromCreateInfo =
    cleanCoverUriCandidate(ci && ci.cover && ci.cover.uri) ||
    cleanCoverUriCandidate(ci && ci.cover_uri) ||
    cleanCoverUriCandidate(ci && ci.room && ci.room.cover && ci.room.cover.uri);
  if (fromCreateInfo) return { coverUri: fromCreateInfo, coverSource: 'createInfo' };

  const fromLiveInfo =
    cleanCoverUriCandidate(li && li.cover && li.cover.uri) ||
    cleanCoverUriCandidate(li && li.cover_uri) ||
    cleanCoverUriCandidate(li && li.room && li.room.cover && li.room.cover.uri);
  if (fromLiveInfo) return { coverUri: fromLiveInfo, coverSource: 'liveInfo' };

  const fromAvatar =
    cleanCoverUriCandidate(ci && ci.user && ci.user.avatar_large && ci.user.avatar_large.uri) ||
    cleanCoverUriCandidate(ci && ci.user && ci.user.avatar_medium && ci.user.avatar_medium.uri) ||
    cleanCoverUriCandidate(ci && ci.user && ci.user.avatar_thumb && ci.user.avatar_thumb.uri) ||
    cleanCoverUriCandidate(li && li.user && li.user.avatar_large && li.user.avatar_large.uri) ||
    cleanCoverUriCandidate(li && li.user && li.user.avatar_medium && li.user.avatar_medium.uri) ||
    cleanCoverUriCandidate(li && li.user && li.user.avatar_thumb && li.user.avatar_thumb.uri);
  if (fromAvatar) return { coverUri: fromAvatar, coverSource: 'avatar' };

  return { coverUri: '', coverSource: 'none' };
}

function resolveCreateRoomCoverUri(params = {}, createInfo = null, liveInfo = null) {
  return resolveCreateRoomCoverInfo(params, createInfo, liveInfo).coverUri;
}

function resolveRetryCreateRoomTopics(
  params,
  createInfo,
  hashtagCatalog,
  previousAttempt,
  nextCoverUri
) {
  const p = params && typeof params === 'object' ? params : {};
  const ci = createInfo && typeof createInfo === 'object' ? createInfo : null;
  const cat = hashtagCatalog && typeof hashtagCatalog === 'object' ? hashtagCatalog : null;
  const prev = previousAttempt && typeof previousAttempt === 'object' ? previousAttempt : null;

  const ciHashtag = sanitizePositiveTopicId(ci && ci.hashtag && ci.hashtag.id);
  const ciGameTag =
    sanitizePositiveTopicId(ci && ci.game_tag && ci.game_tag.id) ||
    sanitizePositiveTopicId(ci && ci.hashtag && ci.hashtag.game_tag && ci.hashtag.game_tag.id);
  const nonGameTopics = cat && Array.isArray(cat.nonGameTopics) ? cat.nonGameTopics : [];
  const nonGameSet = new Set(
    nonGameTopics.map((t) => sanitizePositiveTopicId(t && t.id)).filter(Boolean)
  );
  const gameTags = cat && Array.isArray(cat.tags) ? cat.tags : [];
  const positiveGameTags = gameTags
    .map((t) => sanitizePositiveTopicId(t && t.id))
    .filter(Boolean);
  const positiveGameSet = new Set(positiveGameTags);
  const catDefaultNonGame =
    sanitizePositiveTopicId(cat && cat.defaultNonGameHashtagId) ||
    (nonGameTopics.length > 0 ? sanitizePositiveTopicId(nonGameTopics[0] && nonGameTopics[0].id) : '');
  const catOtherGameTag = sanitizeGameTagId(cat && cat.otherGameTagId, true) || '-1';

  if (p.isGameTopic === false) {
    const candidates = [];
    if (ciHashtag && ciHashtag !== '5' && (nonGameSet.size === 0 || nonGameSet.has(ciHashtag))) {
      candidates.push(ciHashtag);
    }
    if (catDefaultNonGame && catDefaultNonGame !== '5') {
      candidates.push(catDefaultNonGame);
    }
    for (const id of nonGameSet) {
      if (id !== '5') candidates.push(id);
    }
    if (ciHashtag && ciHashtag !== '5') {
      candidates.push(ciHashtag);
    }
    const prevHashtag = prev && prev.hashtagId ? String(prev.hashtagId) : '';
    const alt = candidates.find((id) => id && id !== prevHashtag) || candidates[0] || '';
    if (alt) {
      return { hashtagId: alt, gameTagId: '0' };
    }
    if (ciHashtag === '5' && ciGameTag) {
      return { hashtagId: '5', gameTagId: ciGameTag };
    }
    return { hashtagId: '0', gameTagId: '0' };
  }

  const explicitGameTag = sanitizePositiveTopicId(p.gameTagId);
  const prevGameTag = prev && prev.gameTagId ? String(prev.gameTagId) : '';
  const candidates = [];

  if (explicitGameTag && positiveGameSet.size > 0 && positiveGameSet.has(explicitGameTag)) {
    candidates.push(explicitGameTag);
  }
  if (ciGameTag && (positiveGameSet.size === 0 || positiveGameSet.has(ciGameTag))) {
    candidates.push(ciGameTag);
  }
  if (catOtherGameTag && catOtherGameTag !== '-1') {
    candidates.push(catOtherGameTag);
  }
  if (ciGameTag) {
    candidates.push(ciGameTag);
  }
  for (const id of positiveGameTags) {
    candidates.push(id);
  }
  if (candidates.length === 0) {
    candidates.push(catOtherGameTag);
  }

  const prevCoverUri = prev && prev.coverUri ? String(prev.coverUri) : '';
  const curCoverUri =
    nextCoverUri !== undefined
      ? String(nextCoverUri || '')
      : resolveCreateRoomCoverUri(params, createInfo, null);
  const distinct = candidates.find((id) => id && id !== prevGameTag);
  const chosen =
    (prevGameTag && positiveGameSet.has(prevGameTag) && curCoverUri !== prevCoverUri
      ? prevGameTag
      : '') ||
    distinct ||
    candidates[0] ||
    '-1';
  return { hashtagId: '5', gameTagId: chosen };
}

function buildCreateRoomFormParams(options = {}) {
  const opts = options && typeof options === 'object' ? options : {};
  const params = opts.params && typeof opts.params === 'object' ? opts.params : {};
  const createInfo = opts.createInfo && typeof opts.createInfo === 'object' ? opts.createInfo : null;
  const hashtagCatalog =
    opts.hashtagCatalog && typeof opts.hashtagCatalog === 'object' ? opts.hashtagCatalog : null;
  const liveInfo = opts.liveInfo && typeof opts.liveInfo === 'object' ? opts.liveInfo : null;
  const isRetry = Boolean(opts.isRetry);
  const previousAttempt =
    opts.previousAttempt && typeof opts.previousAttempt === 'object' ? opts.previousAttempt : null;

  const title = sanitizeCreateRoomTitle(params.title, createInfo && createInfo.title);
  let { coverUri, coverSource } = resolveCreateRoomCoverInfo(params, createInfo, liveInfo);
  if (isRetry && coverSource === 'avatar' && previousAttempt && previousAttempt.coverUri === coverUri) {
    coverUri = '';
    coverSource = 'none';
  }

  const { hashtagId, gameTagId } = isRetry
    ? resolveRetryCreateRoomTopics(params, createInfo, hashtagCatalog, previousAttempt, coverUri)
    : buildCreateRoomTopicParams(params, createInfo, hashtagCatalog);

  const form = new URLSearchParams();
  form.set('title', title);
  form.set('live_studio', '1');
  form.set('gen_replay', 'true');
  form.set('chat_auth', '1');
  form.set('gift_auth', '1');
  form.set('age_restricted', '0');
  if (coverUri) {
    form.set('cover_uri', coverUri);
  }
  form.set('close_room_when_close_stream', 'false');
  form.set('hashtag_id', hashtagId);
  form.set('game_tag_id', gameTagId);
  form.set('screenshot_cover_status', '1');
  form.set('multi_stream_scene', '0');
  form.set('chat_l2', '2');
  form.set('star_comment_switch', 'true');
  form.set('multi_stream_source', '1');
  form.set('open_commercial_content_toggle', 'false');
  form.set('commercial_content_promote_myself', 'false');
  form.set('commercial_content_promote_third_party', 'false');
  // Multi-guest (tamu/co-host) aktif bawaan: penonton hanya melihat
  // tombol minta gabung bila room dibuat dengan RTC aktif. Host order
  // 2026-12-22: guest request auto-accept semua, jadi room harus
  // membuka slot tamu sejak live mulai. Callers may pass
  // rtcNetEnabled:false as a fallback if the server rejects it.
  form.set('rtc_net_enabled', opts.rtcNetEnabled === false ? 'false' : 'true');
  form.set('visible_scope_type', '0');

  return {
    form,
    body: form.toString(),
    title,
    coverUri,
    coverSource,
    hashtagId,
    gameTagId,
  };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/modal.00e4f184.js (M={1:1,4:1,2:2,3:3,5:4,6:5})
const BOOST_CARD_GOAL_TIER_LEVEL = Object.freeze({
  1: 1,
  4: 1,
  2: 2,
  3: 3,
  5: 4,
  6: 5,
});

// Provenance: TikTok LIVE Studio 1.41.2 static/js/modal.00e4f184.js consume error status codes
const BOOST_CARD_CONSUME_ERROR_MESSAGES = Object.freeze({
  4003078: "You can't use boost cards right now. Try again later.",
  4003079: 'You can only use one boost card per LIVE.',
  4003080: 'Too many creators are using boost cards right now. Try again later.',
});

function pickNonEmptyString(...values) {
  for (const val of values) {
    if (val === undefined || val === null) continue;
    const s = String(val).trim();
    if (s.length > 0) return s;
  }
  return '';
}

function parseWebcastStatusCode(rawResponse) {
  if (!rawResponse || typeof rawResponse !== 'object') return -1;
  const raw = rawResponse.status_code;
  if (raw === undefined || raw === null || raw === '') return -1;
  const n = Number(raw);
  return Number.isFinite(n) ? Math.trunc(n) : -1;
}

function parseNonNegInt(raw) {
  if (raw === undefined || raw === null || raw === '') return 0;
  const n = Number(raw);
  return Number.isFinite(n) && n > 0 ? Math.trunc(n) : 0;
}

function normalizeUnixSeconds(raw) {
  const n = parseNonNegInt(raw);
  return n > 1e12 ? Math.floor(n / 1000) : n;
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/modal.00e4f184.js & static/js/28455.ec179f97.js:
// GET /webcast/boost/card/list/?ver=2
function buildBoostCardListQuery() {
  const qs = new URLSearchParams();
  qs.set('ver', '2');
  return qs.toString();
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/async/8504.a255e9e0.js updateBoostCards()
// and static/js/modal.00e4f184.js BoostCardUsePanel.
function normalizeBoostCardListResponse(rawResponse) {
  const root = rawResponse && typeof rawResponse === 'object' ? rawResponse : {};
  const data = root.data && typeof root.data === 'object' ? root.data : {};
  const statusCode = parseWebcastStatusCode(root);
  const ok = statusCode === 0;

  if (!ok) {
    const message =
      pickNonEmptyString(data.prompts, data.message, root.prompts, root.message) ||
      `Boost card list failed (status_code=${statusCode})`;
    return {
      ok: false,
      statusCode,
      message,
      cards: [],
      total: 0,
    };
  }

  let rawList = [];
  if (Array.isArray(data.cards)) {
    rawList = data.cards;
  } else if (Array.isArray(data.boost_cards)) {
    rawList = data.boost_cards;
  } else if (Array.isArray(data.card_list)) {
    rawList = data.card_list;
  }

  const cards = [];
  const seen = new Set();
  for (const item of rawList) {
    if (!item || typeof item !== 'object') continue;
    const id = pickNonEmptyString(item.id_str, item.id, item.card_id_str, item.card_id);
    if (!id || id === '0' || seen.has(id)) continue;
    seen.add(id);

    const taskId = pickNonEmptyString(item.task_id, item.taskId);
    const goalTier = parseNonNegInt(
      item.goal_tier !== undefined ? item.goal_tier : item.goalTier
    );
    const rawTier = parseNonNegInt(item.tier);
    const displayLevel =
      BOOST_CARD_GOAL_TIER_LEVEL[goalTier] || (goalTier > 0 ? goalTier : rawTier);

    const name =
      pickNonEmptyString(item.name, item.card_name, item.title) ||
      (displayLevel > 0 ? `Tier ${displayLevel} Boost Card` : 'Boost Card');

    let status = 0;
    const rawStatus =
      item.status !== undefined && item.status !== null && item.status !== ''
        ? item.status
        : item.card_status;
    if (rawStatus !== undefined && rawStatus !== null && rawStatus !== '') {
      const parsedStatus = Number(rawStatus);
      if (Number.isFinite(parsedStatus)) {
        status = Math.trunc(parsedStatus);
      }
    }

    const expireTime = normalizeUnixSeconds(
      item.expire_time !== undefined ? item.expire_time : item.expireTime
    );
    const effectiveDurationSec = parseNonNegInt(
      item.effective_duration !== undefined
        ? item.effective_duration
        : item.effectiveDuration !== undefined
          ? item.effectiveDuration
          : item.effective_duration_sec !== undefined
            ? item.effective_duration_sec
            : item.effectiveDurationSec
    );
    const cardSource = pickNonEmptyString(
      item.card_source,
      item.cardSource,
      item.task_source,
      item.taskSource
    );

    cards.push({
      id,
      taskId,
      name,
      status,
      expireTime,
      effectiveDurationSec,
      cardSource,
    });
  }

  return {
    ok: true,
    statusCode: 0,
    message: '',
    cards,
    total: cards.length,
  };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/modal.00e4f184.js:
// POST /webcast/boost/card/consume/ (x-www-form-urlencoded: card_id, room_id)
function buildConsumeBoostCardPayload(params = {}) {
  const p = params && typeof params === 'object' ? params : {};
  const roomId = pickNonEmptyString(p.roomId, p.room_id);
  const cardId = pickNonEmptyString(p.cardId, p.card_id);
  const taskId = pickNonEmptyString(p.taskId, p.task_id);

  if (!roomId || roomId === '0' || !cardId || cardId === '0') {
    return {
      ok: false,
      error: 'Missing required roomId or cardId',
      roomId: roomId === '0' ? '' : roomId,
      cardId: cardId === '0' ? '' : cardId,
      taskId,
      body: '',
    };
  }

  const form = new URLSearchParams();
  form.set('card_id', cardId);
  form.set('room_id', roomId);

  return {
    ok: true,
    error: '',
    roomId,
    cardId,
    taskId,
    body: form.toString(),
  };
}

function normalizeConsumeBoostCardResponse(rawResponse, fallbackTaskId = '') {
  const root = rawResponse && typeof rawResponse === 'object' ? rawResponse : {};
  const data = root.data && typeof root.data === 'object' ? root.data : {};
  const statusCode = parseWebcastStatusCode(root);
  const ok = statusCode === 0;
  const taskId = pickNonEmptyString(data.task_id, data.taskId, fallbackTaskId);

  if (!ok) {
    const message =
      pickNonEmptyString(data.prompts, data.message, root.prompts, root.message) ||
      BOOST_CARD_CONSUME_ERROR_MESSAGES[statusCode] ||
      `Consume boost card failed (status_code=${statusCode})`;
    return {
      ok: false,
      statusCode,
      message,
      taskId,
      endTime: 0,
    };
  }

  const endTime = normalizeUnixSeconds(
    data.boost_end_time !== undefined
      ? data.boost_end_time
      : data.end_time !== undefined
        ? data.end_time
        : data.endTime
  );

  return {
    ok: true,
    statusCode: 0,
    message: '',
    taskId,
    endTime,
  };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/28455.ec179f97.js (module 615041),
// static/js/liveChatFloat.32bc024a.js (module 615041), and static/js/modal.00e4f184.js:
// POST /webcast/boost/card/ack/ (x-www-form-urlencoded: room_id, ack_type where 1=new tip, 2=panel list)
function buildAckBoostCardPayload(params = {}) {
  const p = params && typeof params === 'object' ? params : {};
  const roomId = pickNonEmptyString(p.roomId, p.room_id);
  if (!roomId || roomId === '0') {
    return {
      ok: false,
      error: 'Missing required roomId',
      roomId: '',
      ackType: 2,
      body: '',
    };
  }

  const rawAckType = p.ackType !== undefined ? p.ackType : p.ack_type;
  const ackType = Number(rawAckType) === 1 ? 1 : 2;
  const form = new URLSearchParams();
  form.set('room_id', roomId);
  form.set('ack_type', String(ackType));

  return {
    ok: true,
    error: '',
    roomId,
    ackType,
    body: form.toString(),
  };
}

function normalizeAckBoostCardResponse(rawResponse) {
  const statusCode = parseWebcastStatusCode(rawResponse);
  return {
    ok: statusCode === 0,
    statusCode,
  };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/28455.ec179f97.js (module 852927):
// GET /webcast/boost/card/boosted_users/?room_id=<roomId>&need_points=true
function buildBoostedUsersQuery(params = {}) {
  const p = params && typeof params === 'object' ? params : {};
  const roomId = pickNonEmptyString(p.roomId, p.room_id);
  if (!roomId || roomId === '0') {
    return {
      ok: false,
      error: 'Missing required roomId',
      roomId: '',
      query: '',
    };
  }

  const qs = new URLSearchParams();
  qs.set('room_id', roomId);
  qs.set('need_points', 'true');

  return {
    ok: true,
    error: '',
    roomId,
    query: qs.toString(),
  };
}

function normalizeBoostedUsersResponse(rawResponse) {
  const root = rawResponse && typeof rawResponse === 'object' ? rawResponse : {};
  const data = root.data && typeof root.data === 'object' ? root.data : {};
  const statusCode = parseWebcastStatusCode(root);
  const ok = statusCode === 0;
  const boostedUsers = ok
    ? parseNonNegInt(
        data.total_users !== undefined
          ? data.total_users
          : data.boosted_users !== undefined
            ? data.boosted_users
            : data.boostedUsers
      )
    : 0;

  return {
    ok,
    statusCode,
    boostedUsers,
  };
}


const IM_SDK_VERSION_CODE = '300400';
const IM_WEBCAST_SDK_VERSION = '1.3.0';
const IM_MAX_INFLATE_BYTES = 8 * 1024 * 1024;

const IM_SOCIAL_ACTION = Object.freeze({
  FOLLOW: 1,
  UNFOLLOW: 2,
  SHARE: 3,
});

const IM_MEMBER_ACTION = Object.freeze({
  ENTER: 1,
  LEAVE: 2,
});

const WEBCAST_IM_PROTO_JSON = {
  nested: {
    webcast: {
      nested: {
        im: {
          nested: {
            PushHeader: {
              fields: {
                key: { type: 'string', id: 1 },
                value: { type: 'string', id: 2 },
              },
            },
            PushFrame: {
              fields: {
                seqid: { type: 'uint64', id: 1 },
                logid: { type: 'uint64', id: 2 },
                service: { type: 'uint64', id: 3 },
                method: { type: 'uint64', id: 4 },
                headers: { rule: 'repeated', type: 'PushHeader', id: 5 },
                payload_encoding: { type: 'string', id: 6 },
                payload_type: { type: 'string', id: 7 },
                payload: { type: 'bytes', id: 8 },
              },
            },
            Message: {
              fields: {
                method: { type: 'string', id: 1 },
                payload: { type: 'bytes', id: 2 },
                msg_id: { type: 'int64', id: 3 },
                msg_type: { type: 'int32', id: 4 },
              },
            },
            Response: {
              fields: {
                messages: { rule: 'repeated', type: 'Message', id: 1 },
                cursor: { type: 'string', id: 2 },
                fetch_interval: { type: 'int64', id: 3 },
                now: { type: 'int64', id: 4 },
                internal_ext: { type: 'string', id: 5 },
                fetch_type: { type: 'int32', id: 6 },
                route_params: { keyType: 'string', type: 'string', id: 7 },
                heartbeat_duration: { type: 'int64', id: 8 },
                need_ack: { type: 'bool', id: 9 },
                push_server: { type: 'string', id: 10 },
              },
            },
            Text: {
              fields: {
                key: { type: 'string', id: 1 },
                default_pattern: { type: 'string', id: 2 },
                pieces: { rule: 'repeated', type: 'TextPiece', id: 4 },
              },
            },
            TextPiece: {
              fields: {
                type: { type: 'int32', id: 1 },
                string_value: { type: 'string', id: 11 },
                user_value: { type: 'TextPieceUser', id: 21 },
                gift_value: { type: 'TextPieceGift', id: 22 },
                pattern_ref_value: { type: 'PatternRef', id: 24 },
              },
            },
            TextPieceUser: {
              fields: {
                user: { type: 'User', id: 1 },
                with_colon: { type: 'bool', id: 2 },
              },
            },
            TextPieceGift: {
              fields: { name_ref: { type: 'PatternRef', id: 2 } },
            },
            PatternRef: {
              fields: { default_pattern: { type: 'string', id: 2 } },
            },
            Common: {
              fields: {
                method: { type: 'string', id: 1 },
                msg_id: { type: 'int64', id: 2 },
                room_id: { type: 'int64', id: 3 },
                create_time: { type: 'int64', id: 4 },
                describe: { type: 'string', id: 7 },
                display_text: { type: 'Text', id: 8 },
              },
            },
            // Verified against OG TikTok LIVE Studio 1.41.2 static/js/40693.87793bf9.js
            Image: {
              fields: {
                url_list: { rule: 'repeated', type: 'string', id: 1 },
                uri: { type: 'string', id: 2 },
              },
            },
            FollowInfo: {
              fields: {
                follow_status: { type: 'int64', id: 3 },
              },
            },
            PayGrade: {
              fields: {
                level: { type: 'int64', id: 6 },
              },
            },
            FansClubData: {
              fields: {
                club_name: { type: 'string', id: 1 },
                level: { type: 'int32', id: 2 },
              },
            },
            FansClub: {
              fields: {
                data: { type: 'FansClubData', id: 1 },
              },
            },
            User: {
              fields: {
                id: { type: 'int64', id: 1 },
                nickname: { type: 'string', id: 3 },
                avatar_thumb: { type: 'Image', id: 9 },
                avatar_medium: { type: 'Image', id: 10 },
                avatar_large: { type: 'Image', id: 11 },
                follow_info: { type: 'FollowInfo', id: 22 },
                pay_grade: { type: 'PayGrade', id: 23 },
                fans_club: { type: 'FansClub', id: 24 },
                display_id: { type: 'string', id: 38 },
              },
            },
            GiftStruct: {
              fields: {
                image: { type: 'Image', id: 1 },
                describe: { type: 'string', id: 2 },
                id: { type: 'int64', id: 5 },
                combo: { type: 'bool', id: 10 },
                type: { type: 'int32', id: 11 },
                diamond_count: { type: 'int32', id: 12 },
                name: { type: 'string', id: 16 },
              },
            },
            ChatMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                user: { type: 'User', id: 2 },
                content: { type: 'string', id: 3 },
              },
            },
            GiftMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                gift_id: { type: 'int64', id: 2 },
                group_count: { type: 'int64', id: 4 },
                repeat_count: { type: 'int64', id: 5 },
                combo_count: { type: 'int64', id: 6 },
                user: { type: 'User', id: 7 },
                repeat_end: { type: 'int32', id: 9 },
                group_id: { type: 'int64', id: 11 },
                gift: { type: 'GiftStruct', id: 15 },
              },
            },
            SocialMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                user: { type: 'User', id: 2 },
                share_type: { type: 'int64', id: 3 },
                action: { type: 'int64', id: 4 },
                follow_count: { type: 'int64', id: 6 },
                share_count: { type: 'int64', id: 8 },
              },
            },
            LikeMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                count: { type: 'int64', id: 2 },
                total: { type: 'int64', id: 3 },
                user: { type: 'User', id: 5 },
              },
            },
            MemberMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                user: { type: 'User', id: 2 },
                member_count: { type: 'int64', id: 3 },
                action: { type: 'int64', id: 10 },
                action_description: { type: 'string', id: 11 },
              },
            },
            RoomUserSeqMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                total: { type: 'int64', id: 3 },
                total_user: { type: 'int64', id: 7 },
              },
            },
            SubNotifyMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                user: { type: 'User', id: 2 },
                sub_month: { type: 'int64', id: 4 },
              },
            },
            EmoteChatMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                user: { type: 'User', id: 2 },
              },
            },
            RoomMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                content: { type: 'string', id: 2 },
                is_welcome: { type: 'bool', id: 7 },
              },
            },
            // Host notices: LIVE Studio 1.41.2, 97933.e38cb75f.js (IM) and
            // 17507.154fdf0e.js (webcast.data.PerceptionDialogInfo / PunishEventInfo).
            NoticeMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                title: { type: 'Text', id: 5 },
                notice_content: { type: 'Text', id: 11 },
              },
            },
            PerceptionDialogInfo: {
              fields: {
                title: { type: 'Text', id: 2 },
                sub_title: { type: 'Text', id: 3 },
              },
            },
            PunishEventInfo: {
              fields: {
                punish_type: { type: 'string', id: 1 },
                punish_reason: { type: 'string', id: 2 },
                punish_id: { type: 'string', id: 3 },
              },
            },
            PerceptionMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                dialog: { type: 'PerceptionDialogInfo', id: 2 },
                punish_info: { type: 'PunishEventInfo', id: 3 },
                toast: { type: 'Text', id: 6 },
              },
            },
            ControlMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
                action: { type: 'int64', id: 2 },
                tips: { type: 'string', id: 3 },
                perception_dialog: { type: 'PerceptionDialogInfo', id: 5 },
                punish_info: { type: 'PunishEventInfo', id: 7 },
              },
            },
            PunishEventMessage: {
              fields: {
                common: { type: 'Common', id: 1 },
              },
            },
          },
        },
      },
    },
  },
};

function safeNonNegInt(raw) {
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 0) return 0;
  return Math.floor(n);
}

function scoreImageUrlFormat(urlStr) {
  try {
    const pathname = new URL(urlStr).pathname.toLowerCase();
    if (/\.(jpe?g|png)$/.test(pathname)) return 4;
    if (/\.(webp|gif)$/.test(pathname)) return 3;
    if (/\.avif$/.test(pathname)) return 2;
    if (/\.(heic|heif)$/.test(pathname)) return 0;
    return 1;
  } catch {
    return 0;
  }
}

function collectOrderedImageUrls(...imageObjs) {
  const candidates = [];
  const seen = new Set();
  let order = 0;
  for (const imgObj of imageObjs) {
    if (!imgObj || typeof imgObj !== 'object') continue;
    const list = Array.isArray(imgObj.url_list)
      ? imgObj.url_list
      : Array.isArray(imgObj.urlList)
        ? imgObj.urlList
        : Array.isArray(imgObj.urlListList)
          ? imgObj.urlListList
          : [];
    for (const raw of list) {
      let u = String(raw || '').trim();
      if (/^http:\/\//i.test(u)) {
        u = 'https://' + u.slice(7);
      }
      if (!/^https:\/\//i.test(u) || seen.has(u)) continue;
      seen.add(u);
      candidates.push({ url: u, score: scoreImageUrlFormat(u), order: order++ });
    }
  }
  candidates.sort((a, b) => b.score - a.score || a.order - b.order);
  const ordered = candidates.slice(0, 6).map((c) => c.url);
  // Windows Chromium cannot decode image/heic natively; if an iOS viewer's url_list only carries
  // .heic/.heif CDN URLs, append .jpeg/.webp sibling fallbacks so public tplv edges still resolve.
  if (candidates.length > 0 && candidates[0].score === 0) {
    for (const c of candidates) {
      if (ordered.length >= 6) break;
      try {
        const parsed = new URL(c.url);
        if (/\.(heic|heif)$/i.test(parsed.pathname)) {
          for (const ext of ['.jpeg', '.webp']) {
            if (ordered.length >= 6) break;
            const alt = new URL(c.url);
            alt.pathname = parsed.pathname.replace(/\.(heic|heif)$/i, ext);
            const altStr = alt.toString();
            if (!seen.has(altStr)) {
              seen.add(altStr);
              ordered.push(altStr);
            }
          }
        }
      } catch {
        // Ignore malformed URLs during fallback expansion.
      }
    }
  }
  return ordered;
}

function selectPreferredImageUrl(...imageObjs) {
  const ordered = collectOrderedImageUrls(...imageObjs);
  return ordered.length > 0 ? ordered[0] : '';
}

function extractFirstImageUrl(imgObj) {
  return selectPreferredImageUrl(imgObj);
}

function detectAvatarImageMime(buf) {
  if (!buf || buf.length < 12) return '';
  // PNG: 89 50 4E 47 0D 0A 1A 0A
  if (
    buf[0] === 0x89 &&
    buf[1] === 0x50 &&
    buf[2] === 0x4e &&
    buf[3] === 0x47 &&
    buf[4] === 0x0d &&
    buf[5] === 0x0a &&
    buf[6] === 0x1a &&
    buf[7] === 0x0a
  ) {
    return 'image/png';
  }
  // JPEG: FF D8 FF
  if (buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff) {
    return 'image/jpeg';
  }
  // WebP: RIFF....WEBP
  if (
    buf[0] === 0x52 &&
    buf[1] === 0x49 &&
    buf[2] === 0x46 &&
    buf[3] === 0x46 &&
    buf[8] === 0x57 &&
    buf[9] === 0x45 &&
    buf[10] === 0x42 &&
    buf[11] === 0x50
  ) {
    return 'image/webp';
  }
  // GIF: GIF87a / GIF89a
  if (
    buf[0] === 0x47 &&
    buf[1] === 0x49 &&
    buf[2] === 0x46 &&
    buf[3] === 0x38 &&
    (buf[4] === 0x37 || buf[4] === 0x39) &&
    buf[5] === 0x61
  ) {
    return 'image/gif';
  }
  // BMP: BM
  if (buf[0] === 0x42 && buf[1] === 0x4d) {
    return 'image/bmp';
  }
  // ISO BMFF (AVIF / HEIC / HEIF): ....ftyp<brand>
  if (buf[4] === 0x66 && buf[5] === 0x74 && buf[6] === 0x79 && buf[7] === 0x70) {
    const brandWindow = buf.subarray(8, Math.min(buf.length, 32)).toString('ascii').toLowerCase();
    if (brandWindow.includes('avif') || brandWindow.includes('avis')) {
      return 'image/avif';
    }
    if (
      brandWindow.includes('heic') ||
      brandWindow.includes('heix') ||
      brandWindow.includes('hevc') ||
      brandWindow.includes('hevx') ||
      brandWindow.includes('mif1') ||
      brandWindow.includes('msf1')
    ) {
      return 'image/heic';
    }
  }
  return '';
}

function isSupportedRawAvatarBuffer(buf) {
  const mime = detectAvatarImageMime(buf);
  return mime === 'image/png' || mime === 'image/jpeg' || mime === 'image/webp';
}

function formatFanLevelRoman(level) {
  const n = safeNonNegInt(level);
  if (n <= 0) return '';
  const romans = ['', 'I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX', 'X'];
  return n < romans.length ? romans[n] : String(n);
}

function formatImUser(userObj) {
  if (!userObj || typeof userObj !== 'object') {
    return {
      userId: '',
      username: 'Viewer',
      displayId: '',
      avatarUrl: '',
      avatarUrls: [],
      isFollower: false,
      badgeLevel: 0,
      fanTier: '',
    };
  }
  const userId = String(userObj.id || '').trim();
  const displayId = String(userObj.displayId || userObj.display_id || '').trim();
  const nickname = String(userObj.nickname || '').trim();
  const username = nickname || displayId || 'Viewer';
  const avatarUrls = collectOrderedImageUrls(
    userObj.avatar_thumb || userObj.avatarThumb,
    userObj.avatar_medium || userObj.avatarMedium,
    userObj.avatar_large || userObj.avatarLarge
  );
  const avatarUrl = avatarUrls[0] || '';
  const followInfo = userObj.follow_info || userObj.followInfo || null;
  const followStatus = safeNonNegInt(
    followInfo && (followInfo.follow_status ?? followInfo.followStatus)
  );
  const payGrade = userObj.pay_grade || userObj.payGrade || null;
  const badgeLevel = safeNonNegInt(payGrade && payGrade.level);
  const fansClub = userObj.fans_club || userObj.fansClub || null;
  const fansLevel = safeNonNegInt(fansClub && fansClub.data && fansClub.data.level);
  return {
    userId,
    username,
    displayId,
    avatarUrl,
    avatarUrls,
    isFollower: followStatus >= 1,
    badgeLevel,
    fanTier: formatFanLevelRoman(fansLevel),
  };
}

// 1.41.2 module 592493: render textual pieces of TikTok's fallback pattern.
// No inferred violation labels, translations or reasons.
function hostText(text) {
  const pattern = text?.default_pattern || '';
  return pattern.replace(/\{(\d*):*[^{}]*\}/g, (_, index) => {
    const piece = text.pieces?.[Number(index)];
    switch (piece?.type) {
      case 1: return piece.string_value || '';
      case 11: {
        const name = piece.user_value?.user?.nickname;
        return name && piece.user_value.with_colon ? `${name}:` : name || '';
      }
      case 12: return piece.gift_value?.name_ref?.default_pattern || '';
      case 14: return piece.pattern_ref_value?.default_pattern || '';
      default: return '';
    }
  }).trim();
}

const STATIC_ASSET_URL_PATH_RE = /\.(?:png|jpe?g|webp|gif|avif|heic|heif|svg|ico|mp4|mp3|wav)$/i;

const HOST_VIOLATION_KEYWORDS_RE =
  /\b(?:violation|violat(?:ed|ing)|suspend(?:ed)?|restrict(?:ed|ion)?|terminat(?:ed|ion)|ban(?:ned)?|penalt(?:y|ies)|punish(?:ed|ment)?|community\s+guidelines|age[- ]restricted|copyright|appeal)\b|\b(?:pelanggaran|melanggar|dibatasi|pembatasan|dihentikan|ditangguhkan|diblokir|banding)\b/i;

const APPEAL_PRIORITY_KEYS = Object.freeze([
  'appeal_url',
  'appealUrl',
  'detail_url',
  'detailUrl',
  'target_url',
  'targetUrl',
  'link_url',
  'linkUrl',
  'lynx_url',
  'lynxUrl',
  'web_url',
  'webUrl',
  'schema',
  'url',
]);

function normalizeCandidateAppealUrl(candidate) {
  const cleaned = String(candidate || '')
    .trim()
    .replace(/[.,;:!?)'"\]>]+$/g, '');
  const valid = validateTikTokAppealUrl(cleaned);
  if (!valid) return '';
  try {
    if (STATIC_ASSET_URL_PATH_RE.test(new URL(valid).pathname)) {
      return '';
    }
  } catch {
    return '';
  }
  return valid;
}

function extractTikTokAppealUrlFromString(rawText) {
  if (typeof rawText !== 'string' || rawText.length === 0) return '';
  const unescaped = rawText.includes('\\/') ? rawText.replace(/\\\//g, '/') : rawText;

  const directMatches = unescaped.match(/https:\/\/[^\s"'<>)\]\x00-\x1f\x7f\\]+/gi);
  if (directMatches) {
    for (const m of directMatches) {
      const valid = normalizeCandidateAppealUrl(m);
      if (valid) return valid;
    }
  }

  const encodedMatches = unescaped.match(/https%3A%2F%2F[A-Za-z0-9_.~%+-]+/gi);
  if (encodedMatches) {
    for (const m of encodedMatches) {
      try {
        const decoded = decodeURIComponent(m);
        const valid = normalizeCandidateAppealUrl(decoded);
        if (valid) return valid;
      } catch {
        // Ignore malformed percent-encoding in non-URL strings.
      }
    }
  }

  return '';
}

function extractTikTokAppealUrl(...sources) {
  const visited = new WeakSet();

  function walk(node, depth) {
    if (node === null || node === undefined || depth > 7) return '';
    if (typeof node === 'string') {
      return extractTikTokAppealUrlFromString(node);
    }
    if (Buffer.isBuffer(node) || node instanceof Uint8Array) {
      if (node.length === 0) return '';
      const buf = Buffer.isBuffer(node) ? node : Buffer.from(node);
      const slice = buf.length > 65536 ? buf.subarray(0, 65536) : buf;
      return extractTikTokAppealUrlFromString(slice.toString('utf8'));
    }
    if (typeof node !== 'object') return '';
    if (visited.has(node)) return '';
    visited.add(node);

    if (Array.isArray(node)) {
      for (const item of node) {
        const found = walk(item, depth + 1);
        if (found) return found;
      }
      return '';
    }

    for (const key of APPEAL_PRIORITY_KEYS) {
      if (Object.prototype.hasOwnProperty.call(node, key)) {
        const found = walk(node[key], depth + 1);
        if (found) return found;
      }
    }

    for (const [key, val] of Object.entries(node)) {
      if (key === 'user' || key === 'avatar_thumb' || key === 'avatar_medium' || key === 'avatar_large') {
        continue;
      }
      const found = walk(val, depth + 1);
      if (found) return found;
    }
    return '';
  }

  for (const src of sources) {
    const found = walk(src, 0);
    if (found) return found;
  }
  return '';
}

function detectHostNoticeViolation({
  method = '',
  msg = null,
  punishId = '',
  title = '',
  body = '',
  toast = '',
  tips = '',
  appealUrl = '',
} = {}) {
  if (punishId && String(punishId).trim().length > 0) {
    return true;
  }
  if (method === 'WebcastPunishEventMessage' || method === 'PunishEventMessage') {
    return true;
  }
  const info = msg && (msg.punish_info || msg.punishInfo);
  if (
    info &&
    Boolean(
      info.punish_id ||
        info.punishId ||
        info.punish_type ||
        info.punishType
    )
  ) {
    return true;
  }
  if (method === 'WebcastControlMessage') {
    const action = Number(msg && msg.action);
    if (action === 2 || action === 3 || action === 4) {
      return true;
    }
  }
  if (appealUrl) {
    return true;
  }
  for (const text of [title, body, toast, tips]) {
    if (typeof text === 'string' && text && HOST_VIOLATION_KEYWORDS_RE.test(text)) {
      return true;
    }
  }
  return false;
}

// The main window in 23565.46fad8ad.js handles NoticeMessage, IMMsg.Perception
// and ControlMessage separately. Module 215106 retracts matching credit mutes.
function hostNotice(method, msg, outerId, rawPayloadBuf = null) {
  if (!msg || typeof msg !== 'object') return null;
  const info = msg.punish_info || msg.punishInfo;
  const perception = method === 'WebcastPerceptionMessage';
  const isPunishMsg =
    method === 'WebcastPunishEventMessage' || method === 'PunishEventMessage';
  if (perception && !info) return null;
  const punishId = String((info && (info.punish_id || info.punishId)) || msg.punish_id || msg.punishId || '').trim();
  const event = {
    kind: 'hostNotice',
    msgId: String(msg.common?.msg_id || msg.common?.msgId || outerId || ''),
    roomId: String(msg.common?.room_id || msg.common?.roomId || ''),
    punishId,
  };
  if (perception && info.punish_type === 'muting_cancel' && info.punish_reason === 'CREDIT_MUTE') {
    return event.punishId ? { ...event, retract: true } : null;
  }
  if (method === 'WebcastNoticeMessage') {
    event.title = typeof msg.title === 'string' ? msg.title.trim() : hostText(msg.title);
    event.body =
      typeof msg.notice_content === 'string'
        ? msg.notice_content.trim()
        : hostText(msg.notice_content);
  } else if (isPunishMsg) {
    const titleStr = typeof msg.title === 'string' ? msg.title.trim() : hostText(msg.title);
    const bodyStr =
      (typeof msg.body === 'string' && msg.body.trim()) ||
      (typeof msg.content === 'string' && msg.content.trim()) ||
      hostText(msg.sub_title || msg.notice_content || msg.common?.display_text) ||
      String(msg.common?.describe || '').trim();
    const toastStr = typeof msg.toast === 'string' ? msg.toast.trim() : hostText(msg.toast);
    if (titleStr) event.title = titleStr;
    if (bodyStr) event.body = bodyStr;
    if (toastStr) event.toast = toastStr;
  } else {
    const dialog = perception ? msg.dialog : msg.perception_dialog || msg.perceptionDialog;
    if (dialog?.title?.key && dialog.sub_title?.key) {
      event.title = hostText(dialog.title);
      event.body = hostText(dialog.sub_title);
    }
    if (perception && msg.toast) {
      event.toast = typeof msg.toast === 'string' ? msg.toast.trim() : hostText(msg.toast);
    }
    if (method === 'WebcastControlMessage' && !event.title && !event.body) {
      const tips = String(msg.tips || '').trim();
      const action = Number(msg.action);
      if (
        tips &&
        (Boolean(info) ||
          ((action === 2 || action === 3 || action === 4) &&
            (HOST_VIOLATION_KEYWORDS_RE.test(tips) ||
              Boolean(extractTikTokAppealUrl(tips, rawPayloadBuf)))))
      ) {
        event.body = tips;
      }
    }
  }
  if (!event.title && !event.body && !event.toast) {
    return null;
  }
  const appealUrl = extractTikTokAppealUrl(
    msg,
    event.title,
    event.body,
    event.toast,
    msg.tips,
    rawPayloadBuf
  );
  if (appealUrl) {
    event.appealUrl = appealUrl;
  }
  event.isViolation = Boolean(
    detectHostNoticeViolation({
      method,
      msg,
      punishId: event.punishId,
      title: event.title,
      body: event.body,
      toast: event.toast,
      tips: msg.tips,
      appealUrl,
    })
  );
  return event;
}


// Guest/co-host (link-mic) requests: this source has NO MediaSDK/bridge guest
// API and the embedded Webcast IM proto above has no LinkMic/Guest message
// type, so such an event cannot be decoded or accepted here. If TikTok ever
// pushes one, surface it (method name only, payload undecoded) instead of
// silently dropping it, so the host at least sees that a request arrived.
const GUEST_REQUEST_METHOD_RE = /link_?mic|multi_?guest|co_?host|guest/i;
function isGuestRequestMethod(method) {
  return GUEST_REQUEST_METHOD_RE.test(String(method || ''));
}

function createWebcastImCodec() {
  const root = protobuf.Root.fromJSON(WEBCAST_IM_PROTO_JSON);
  const PushFrame = root.lookupType('webcast.im.PushFrame');
  const Response = root.lookupType('webcast.im.Response');
  const ChatMessage = root.lookupType('webcast.im.ChatMessage');
  const GiftMessage = root.lookupType('webcast.im.GiftMessage');
  const SocialMessage = root.lookupType('webcast.im.SocialMessage');
  const LikeMessage = root.lookupType('webcast.im.LikeMessage');
  const MemberMessage = root.lookupType('webcast.im.MemberMessage');
  const RoomUserSeqMessage = root.lookupType('webcast.im.RoomUserSeqMessage');
  const SubNotifyMessage = root.lookupType('webcast.im.SubNotifyMessage');
  const EmoteChatMessage = root.lookupType('webcast.im.EmoteChatMessage');
  const RoomMessage = root.lookupType('webcast.im.RoomMessage');
      const ControlMessage = root.lookupType('webcast.im.ControlMessage');
      const NoticeMessage = root.lookupType('webcast.im.NoticeMessage');
      const PerceptionMessage = root.lookupType('webcast.im.PerceptionMessage');
      const PunishEventMessage = root.lookupType('webcast.im.PunishEventMessage');

  const toObjOpts = { longs: String, defaults: false, arrays: true, objects: true };

  function decodeResponse(buf) {
    if (!buf || buf.length === 0) return null;
    const u8 = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
    const decoded = Response.decode(u8);
    const obj = Response.toObject(decoded, { ...toObjOpts, bytes: Buffer });
    return {
      messages: Array.isArray(obj.messages) ? obj.messages : [],
      cursor: String(obj.cursor || ''),
      fetchInterval: safeNonNegInt(obj.fetch_interval || obj.fetchInterval || 1000),
      now: safeNonNegInt(obj.now || 0),
      internalExt: String(obj.internal_ext || obj.internalExt || ''),
      fetchType: safeNonNegInt(obj.fetch_type || obj.fetchType || 0),
      routeParams:
        obj.route_params && typeof obj.route_params === 'object'
          ? obj.route_params
          : obj.routeParams && typeof obj.routeParams === 'object'
            ? obj.routeParams
            : {},
      heartbeatDuration: safeNonNegInt(obj.heartbeat_duration || obj.heartbeatDuration || 10000),
      needAck: Boolean(obj.need_ack || obj.needAck),
      pushServer: String(obj.push_server || obj.pushServer || '').trim(),
    };
  }

  function decodePushFrame(buf) {
    if (!buf || buf.length === 0) return null;
    const u8 = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
    const frameMsg = PushFrame.decode(u8);
    const frameObj = PushFrame.toObject(frameMsg, { ...toObjOpts, bytes: Buffer });
    const headers = {};
    for (const h of Array.isArray(frameObj.headers) ? frameObj.headers : []) {
      if (h && h.key) {
        headers[String(h.key)] = String(h.value || '');
      }
    }
    const payloadType = String(frameObj.payload_type || frameObj.payloadType || '');
    const rawPayload = frameObj.payload ? Buffer.from(frameObj.payload) : Buffer.alloc(0);
    let response = null;
    let compressed = false;

    if (payloadType === 'msg' && rawPayload.length > 0) {
      let body = rawPayload;
      if (headers.compress_type === 'gzip') {
        compressed = true;
        body = zlib.gunzipSync(rawPayload, { maxOutputLength: IM_MAX_INFLATE_BYTES });
      }
      response = decodeResponse(body);
    }

    return {
      seqid: String(frameObj.seqid || '0'),
      logid: String(frameObj.logid || '0'),
      payloadType,
      headers,
      compressed,
      response,
    };
  }

  function encodeAckFrame(logid, internalExt) {
    const msg = PushFrame.create({
      logid: String(logid || '0'),
      payload_type: 'ack',
      payload: Buffer.from(String(internalExt || ''), 'utf8'),
    });
    return Buffer.from(PushFrame.encode(msg).finish());
  }

  function encodeHeartbeatFrame() {
    const msg = PushFrame.create({ payload_type: 'hb' });
    return Buffer.from(PushFrame.encode(msg).finish());
  }

  function normalizeImMessages(messages) {
    const events = [];
    let viewerCount = null;
    let totalLikes = null;

    for (const item of Array.isArray(messages) ? messages : []) {
      if (!item || !item.method || !item.payload) continue;
      const method = String(item.method);
      const payloadBuf = Buffer.isBuffer(item.payload) ? item.payload : Buffer.from(item.payload);
      const outerMsgId = String(item.msg_id || item.msgId || '');

      try {
        if (method === 'WebcastChatMessage') {
          const o = ChatMessage.toObject(ChatMessage.decode(payloadBuf), toObjOpts);
          const content = String(o.content || '').trim();
          if (!content) continue;
          const user = formatImUser(o.user);
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'chat',
            msgId,
            ...user,
            text: content,
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (method === 'WebcastGiftMessage') {
          const o = GiftMessage.toObject(GiftMessage.decode(payloadBuf), toObjOpts);
          const user = formatImUser(o.user);
          const gift = o.gift && typeof o.gift === 'object' ? o.gift : {};
          const giftId = String(o.gift_id || o.giftId || gift.id || '');
          const giftName = String(gift.name || gift.describe || `Gift #${giftId || '?'}`).trim();
          const repeatCount = Math.max(
            1,
            safeNonNegInt(o.repeat_count || o.repeatCount),
            safeNonNegInt(o.combo_count || o.comboCount)
          );
          const diamondEach = safeNonNegInt(gift.diamond_count || gift.diamondCount);
          const repeatEnd = safeNonNegInt(o.repeat_end || o.repeatEnd);
          const isCombo = Boolean(gift.combo);
          const groupId = String(o.group_id || o.groupId || '');
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'gift',
            msgId,
            ...user,
            giftId,
            giftName,
            giftIcon: selectPreferredImageUrl(gift.image),
            count: repeatCount,
            diamonds: diamondEach * repeatCount,
            repeatEnd: repeatEnd !== 0,
            isCombo,
            groupId,
            text: `sent ${giftName}`,
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (method === 'WebcastSocialMessage') {
          const o = SocialMessage.toObject(SocialMessage.decode(payloadBuf), toObjOpts);
          const action = safeNonNegInt(o.action);
          const user = formatImUser(o.user);
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          const ts = safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now();
          if (action === IM_SOCIAL_ACTION.FOLLOW) {
            events.push({
              kind: 'follow',
              msgId,
              ...user,
              count: safeNonNegInt(o.follow_count || o.followCount),
              text: 'followed the host',
              timestampMs: ts,
            });
          } else if (action === IM_SOCIAL_ACTION.SHARE) {
            events.push({
              kind: 'share',
              msgId,
              ...user,
              count: safeNonNegInt(o.share_count || o.shareCount),
              text: 'shared the LIVE',
              timestampMs: ts,
            });
          }
        } else if (method === 'WebcastLikeMessage') {
          const o = LikeMessage.toObject(LikeMessage.decode(payloadBuf), toObjOpts);
          const user = formatImUser(o.user);
          const count = Math.max(1, safeNonNegInt(o.count));
          const total = safeNonNegInt(o.total);
          if (total > 0) totalLikes = total;
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'like',
            msgId,
            ...user,
            count,
            totalLikes: total,
            text: 'liked the LIVE',
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (method === 'WebcastMemberMessage') {
          const o = MemberMessage.toObject(MemberMessage.decode(payloadBuf), toObjOpts);
          const action = safeNonNegInt(o.action);
          const memberCount = safeNonNegInt(o.member_count || o.memberCount);
          if (memberCount > 0 && viewerCount === null) viewerCount = memberCount;
          if (action === IM_MEMBER_ACTION.ENTER) {
            const user = formatImUser(o.user);
            const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
            events.push({
              kind: 'join',
              msgId,
              ...user,
              count: memberCount,
              text: 'joined',
              timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
            });
          }
        } else if (method === 'WebcastRoomUserSeqMessage') {
          const o = RoomUserSeqMessage.toObject(RoomUserSeqMessage.decode(payloadBuf), toObjOpts);
          viewerCount = safeNonNegInt(o.total);
        } else if (method === 'WebcastSubNotifyMessage') {
          const o = SubNotifyMessage.toObject(SubNotifyMessage.decode(payloadBuf), toObjOpts);
          const user = formatImUser(o.user);
          const subMonth = Math.max(1, safeNonNegInt(o.sub_month || o.subMonth));
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'subscribe',
            msgId,
            ...user,
            count: subMonth,
            text: subMonth > 1 ? `subscribed (${subMonth} months)` : 'subscribed',
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (method === 'WebcastEmoteChatMessage') {
          const o = EmoteChatMessage.toObject(EmoteChatMessage.decode(payloadBuf), toObjOpts);
          const user = formatImUser(o.user);
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'chat',
            msgId,
            ...user,
            text: '[Emote]',
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (method === 'WebcastRoomMessage') {
          const o = RoomMessage.toObject(RoomMessage.decode(payloadBuf), toObjOpts);
          const content = String(o.content || (o.common && o.common.describe) || '').trim();
          if (!content) continue;
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          events.push({
            kind: 'system',
            msgId,
            userId: '',
            username: 'TikTok LIVE',
            displayId: '',
            text: content,
            timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
          });
        } else if (
          method === 'WebcastNoticeMessage' ||
          method === 'WebcastPerceptionMessage' ||
          method === 'WebcastControlMessage' ||
          method === 'WebcastPunishEventMessage' ||
          method === 'PunishEventMessage'
        ) {
          let o = null;
          const isPunish =
            method === 'WebcastPunishEventMessage' || method === 'PunishEventMessage';
          if (isPunish && payloadBuf.length > 0 && payloadBuf[0] === 0x7b) {
            try {
              const parsedJson = JSON.parse(payloadBuf.toString('utf8'));
              if (parsedJson && typeof parsedJson === 'object') {
                o = parsedJson;
              }
            } catch {
              // Fall back to protobuf Common decoding below.
            }
          }
          const type =
            method === 'WebcastNoticeMessage'
              ? NoticeMessage
              : method === 'WebcastPerceptionMessage'
                ? PerceptionMessage
                : isPunish
                  ? PunishEventMessage
                  : ControlMessage;
          if (!o) {
            o = type.toObject(type.decode(payloadBuf), toObjOpts);
          }
          const notice = hostNotice(method, o, outerMsgId, payloadBuf);
          if (notice) events.push(notice);
          if (type !== ControlMessage) continue;
          const tips = String(o.tips || '').trim();
          const action = safeNonNegInt(o.action);
          const msgId = String((o.common && (o.common.msg_id || o.common.msgId)) || outerMsgId);
          if (tips) {
            events.push({
              kind: 'system',
              msgId,
              userId: '',
              username: 'TikTok LIVE',
              displayId: '',
              count: action,
              text: tips,
              timestampMs: safeNonNegInt(o.common && (o.common.create_time || o.common.createTime)) || Date.now(),
            });
          }
        } else if (isGuestRequestMethod(method)) {
          // Unknown guest/link-mic IM event: no proto schema in this source,
          // so forward the method name undecoded (see helper comment above).
          events.push({
            kind: 'guestRequest',
            msgId: outerMsgId,
            method,
            userId: '',
            username: 'Viewer',
            displayId: '',
            text: `Guest request event (${method})`,
            timestampMs: Date.now(),
          });
        }
      } catch {
        // Skip malformed individual sub-message without breaking the rest of the frame
      }
    }

    return { events, viewerCount, totalLikes };
  }

  return {
    root,
    PushFrame,
    Response,
    ChatMessage,
    GiftMessage,
    SocialMessage,
    LikeMessage,
    MemberMessage,
    RoomUserSeqMessage,
    SubNotifyMessage,
    RoomMessage,
    decodeResponse,
    decodePushFrame,
    encodeAckFrame,
    encodeHeartbeatFrame,
    normalizeImMessages,
  };
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/async/97291.67755e8f.js + async/8504.a255e9e0.js
function buildImFetchUrl({
  host = 'https://webcast.tiktokv.com',
  roomId,
  deviceId = '',
  cursor = '',
  internalExt = '',
  fetchRule = 1,
  lastRtt = '0',
  tz = 'UTC',
  locale = 'en-US',
} = {}) {
  const cleanHost = String(host || 'https://webcast.tiktokv.com').replace(/\/+$/, '');
  const u = new URL(`${cleanHost}/webcast/im/fetch/`);
  const did = String(deviceId || '').trim();
  const params = {
    aid: '8311',
    app_name: 'tiktok_live_studio',
    channel: 'studio',
    live_id: '12',
    device_platform: 'web',
    sup_ws_ds_opt: '1',
    version_code: IM_SDK_VERSION_CODE,
    resp_content_type: 'protobuf',
    did_rule: did ? '0' : '3',
    device_id: did,
    identity: 'anchor',
    room_id: String(roomId || '').trim(),
    fetch_rule: String(fetchRule || 1),
    cursor: String(cursor || ''),
    internal_ext: String(internalExt || ''),
    last_rtt: String(lastRtt ?? '0'),
    app_language: 'en',
    browser_language: String(locale || 'en-US'),
    tz_name: String(tz || 'UTC'),
  };
  for (const [k, v] of Object.entries(params)) {
    u.searchParams.set(k, v);
  }
  return u.toString();
}

function buildImWebSocketUrl({
  pushServer,
  routeParams = {},
  roomId,
  deviceId = '',
  cursor = '',
  internalExt = '',
} = {}) {
  const base = String(pushServer || '').trim();
  if (!base) return '';
  const u = new URL(base);
  const query = {
    app_name: 'tiktok_live_studio',
    aid: '8311',
    channel: 'studio',
    live_id: '12',
    sup_ws_ds_opt: '1',
    version_code: IM_SDK_VERSION_CODE,
    webcast_sdk_version: IM_WEBCAST_SDK_VERSION,
    update_version_code: IM_WEBCAST_SDK_VERSION,
    compress: 'gzip',
    identity: 'anchor',
    room_id: String(roomId || '').trim(),
    device_id: String(deviceId || '').trim(),
    cursor: String(cursor || ''),
    internal_ext: String(internalExt || ''),
    ...(routeParams && typeof routeParams === 'object' ? routeParams : {}),
  };
  for (const [k, v] of Object.entries(query)) {
    if (v !== undefined && v !== null) {
      u.searchParams.set(k, String(v));
    }
  }
  return u.toString();
}

// Provenance: TikTok LIVE Studio 1.41.2 static/js/36399.62a12b47.js (/webcast/room/chat/)
function buildRoomChatPayload({ roomId, content, nowMs = Date.now() } = {}) {
  const rid = String(roomId || '').trim();
  const text = String(content || '').trim();
  if (!rid) throw new Error('room_id is required');
  if (!text) throw new Error('content is required');
  return {
    room_id: rid,
    content: text,
    client_start_timestamp_millisecond: Math.floor(Number(nowMs) || Date.now()),
  };
}


module.exports = {
  sanitizePositiveTopicId,
  sanitizeGameTagId,
  parseHashtagListResponse,
  parseGameTagsResponse,
  buildCreateRoomTopicParams,
  sanitizeCreateRoomTitle,
  resolveCreateRoomCoverInfo,
  resolveCreateRoomCoverUri,
  resolveRetryCreateRoomTopics,
  buildCreateRoomFormParams,
  buildBoostCardListQuery,
  normalizeBoostCardListResponse,
  buildConsumeBoostCardPayload,
  normalizeConsumeBoostCardResponse,
  buildAckBoostCardPayload,
  normalizeAckBoostCardResponse,
  buildBoostedUsersQuery,
  normalizeBoostedUsersResponse,
  IM_SOCIAL_ACTION,
  IM_MEMBER_ACTION,
  extractTikTokAppealUrl,
  detectHostNoticeViolation,
  hostNotice,
  createWebcastImCodec,
  isGuestRequestMethod,
  collectOrderedImageUrls,
  selectPreferredImageUrl,
  detectAvatarImageMime,
  isSupportedRawAvatarBuffer,
  buildImFetchUrl,
  buildImWebSocketUrl,
  buildRoomChatPayload,
};
