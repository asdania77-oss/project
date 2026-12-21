'use strict';

/**
 * Serializes headless shared-texture display negotiation.
 *
 * Canvas resizes can arrive in bursts (window drag, scene switch, layout
 * viewport updates). Running negotiateDisplay concurrently would race the
 * MediaSDK createTexture request/response pairing in bridge.js, so calls
 * are coalesced: while one negotiation is in flight, only the most recent
 * requested size is kept and negotiated next. Callers always resolve with
 * the result of the negotiation that satisfied (or superseded) their size.
 */
function createDisplayScheduler(state, negotiateDisplay) {
  let inFlight = null;
  let pending = null;

  async function run(width, height) {
    let result = false;
    try {
      result = await negotiateDisplay(width, height);
    } catch {
      result = false;
    }
    if (pending) {
      const next = pending;
      pending = null;
      const nextResult = await run(next.width, next.height);
      for (const resolve of next.waiters) resolve(nextResult);
      return nextResult;
    }
    inFlight = null;
    return result;
  }

  return function ensureHeadlessSharedTextureSurface(width, height) {
    const w = Math.max(0, Math.floor(Number(width) || 0));
    const h = Math.max(0, Math.floor(Number(height) || 0));
    if (!w || !h) return Promise.resolve(false);
    if (
      state &&
      state.stTextureId &&
      state.stTextureWidth === w &&
      state.stTextureHeight === h &&
      !inFlight &&
      !pending
    ) {
      // Already negotiated at this size; still re-run the cheap cached
      // path in negotiateDisplay so EnablePreview is re-asserted.
      inFlight = run(w, h);
      return inFlight;
    }
    if (inFlight) {
      if (!pending || pending.width !== w || pending.height !== h) {
        const waiters = pending ? pending.waiters : [];
        pending = { width: w, height: h, waiters };
      }
      return new Promise((resolve) => pending.waiters.push(resolve));
    }
    inFlight = run(w, h);
    return inFlight;
  };
}

module.exports = { createDisplayScheduler };
