'use strict';

module.exports = function createBoostRpcHandlers(ctx) {
  const {
    buildAckBoostCardPayload,
    buildBoostCardListQuery,
    buildBoostedUsersQuery,
    buildConsumeBoostCardPayload,
    https,
    normalizeAckBoostCardResponse,
    normalizeBoostCardListResponse,
    normalizeBoostedUsersResponse,
    normalizeConsumeBoostCardResponse,
    state,
    syncSessionCookiesAcrossDomains,
    ttFetchJson,
  } = ctx;

  return {
  // Exact port of TikTok LIVE Studio 1.41.2 modal.00e4f184.js & 28455.ec179f97.js
  // GET /webcast/boost/card/list/?ver=2
  'webcast.getBoostCards': async () => {
    await syncSessionCookiesAcrossDomains().catch(() => {});
    const hostCandidates = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);
    const query = buildBoostCardListQuery();

    let lastResp = null;
    let lastErr = null;
    for (const host of hostCandidates) {
      try {
        const resp = await ttFetchJson(`${host}/webcast/boost/card/list/?${query}`);
        if (resp && resp.status_code === 0) {
          state.webcastBaseUrl = host;
          return normalizeBoostCardListResponse(resp);
        }
        if (resp && typeof resp.status_code === 'number') {
          lastResp = resp;
        }
      } catch (err) {
        lastErr = err;
      }
    }
    if (lastResp) {
      return normalizeBoostCardListResponse(lastResp);
    }
    return {
      ok: false,
      statusCode: -1,
      message: lastErr ? String(lastErr instanceof Error ? lastErr.message : lastErr) : 'No response from Webcast server',
      cards: [],
      total: 0,
    };
  },

  // Exact port of TikTok LIVE Studio 1.41.2 modal.00e4f184.js
  // POST /webcast/boost/card/consume/ (card_id, room_id; 1.41.2 does not call ack on consume)
  'webcast.consumeBoostCard': async (params = {}) => {
    const built = buildConsumeBoostCardPayload(params);
    if (!built.ok) {
      return {
        ok: false,
        statusCode: -1,
        message: built.error,
        taskId: built.taskId,
        endTime: 0,
      };
    }

    await syncSessionCookiesAcrossDomains().catch(() => {});
    const hostCandidates = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);

    let lastErr = null;
    for (const host of hostCandidates) {
      try {
        const resp = await ttFetchJson(`${host}/webcast/boost/card/consume/`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
          body: built.body,
        });
        if (resp && typeof resp.status_code === 'number') {
          if (resp.status_code === 0) {
            state.webcastBaseUrl = host;
          }
          return normalizeConsumeBoostCardResponse(resp, built.taskId);
        }
      } catch (err) {
        lastErr = err;
      }
    }

    return {
      ok: false,
      statusCode: -1,
      message: lastErr ? String(lastErr instanceof Error ? lastErr.message : lastErr) : 'No response from Webcast server',
      taskId: built.taskId,
      endTime: 0,
    };
  },

  // Exact port of TikTok LIVE Studio 1.41.2 28455.ec179f97.js (module 615041),
  // liveChatFloat.32bc024a.js (module 615041), and modal.00e4f184.js
  // POST /webcast/boost/card/ack/ (room_id, ack_type)
  'webcast.ackBoostCard': async (params = {}) => {
    const built = buildAckBoostCardPayload(params);
    if (!built.ok) {
      return { ok: false, statusCode: -1 };
    }

    await syncSessionCookiesAcrossDomains().catch(() => {});
    const hostCandidates = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);

    for (const host of hostCandidates) {
      try {
        const resp = await ttFetchJson(`${host}/webcast/boost/card/ack/`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
          body: built.body,
        });
        if (resp && typeof resp.status_code === 'number') {
          if (resp.status_code === 0) {
            state.webcastBaseUrl = host;
          }
          return normalizeAckBoostCardResponse(resp);
        }
      } catch {}
    }

    return { ok: false, statusCode: -1 };
  },

  // Exact port of TikTok LIVE Studio 1.41.2 28455.ec179f97.js (module 852927)
  // GET /webcast/boost/card/boosted_users/?room_id=<roomId>&need_points=true
  'webcast.getBoostedUsers': async (params = {}) => {
    const built = buildBoostedUsersQuery(params);
    if (!built.ok) {
      return { ok: false, statusCode: -1, boostedUsers: 0 };
    }

    const hostCandidates = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);

    let lastResp = null;
    for (const host of hostCandidates) {
      try {
        const resp = await ttFetchJson(`${host}/webcast/boost/card/boosted_users/?${built.query}`);
        if (resp && resp.status_code === 0) {
          state.webcastBaseUrl = host;
          return normalizeBoostedUsersResponse(resp);
        }
        if (resp && typeof resp.status_code === 'number') {
          lastResp = resp;
        }
      } catch {}
    }

    if (lastResp) {
      return normalizeBoostedUsersResponse(lastResp);
    }
    return { ok: false, statusCode: -1, boostedUsers: 0 };
  },

  };
};
