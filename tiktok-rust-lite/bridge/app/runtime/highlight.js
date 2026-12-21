'use strict';

// TikTok processes the recording. Never start a local recorder or retry a cut automatically.
function highlights(ctx, now) {
  const { state, ttFetchJson, sendEvent } = ctx;
  let shortcut, generation = 0, lastPress = -Infinity;
  let pending = false;
  const current = () => ctx.currentLiveRoom();
  const live = room => room && current() === room && !state.shuttingDown &&
    state.mediaSdkReady && state.isStreaming && state.activeStreamId && !state.isPaused;

  function clear() {
    const old = shortcut;
    shortcut = null;
    if (old) {
      try { ctx.electron.globalShortcut.unregister(old.key); } catch { /* shutting down */ }
    }
  }

  async function cut(roomId) {
    const room = current();
    if (!live(room) || room.id !== roomId) return 'offline';
    if (!room.allowHighlight) return 'unavailable';
    const time = now();
    if (room.startedAt == null || time - room.startedAt < 120000) return 'early';
    if (pending || time - lastPress < 2500) return 'busy';
    pending = true;
    lastPress = time;
    const end = Math.floor(time / 1000);
    try {
      const reply = await ttFetchJson(room.host + '/webcast/game/live_fragment/cut/', {
        method: 'POST', timeoutMs: 10000, rejectRedirect: true,
        headers: { 'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8' },
        body: new URLSearchParams({ room_id: room.id, end_time: String(end),
          title: 'highlight ' + end, cut_case: '1', fragment_id: '0' }).toString(),
      });
      if (!live(room)) return 'offline';
      if (reply?.status_code === 0) return 'accepted';
      return typeof reply?.status_code === 'number' ? 'rejected' : 'unknown';
    } catch { return 'unknown'; }
    finally { pending = false; }
  }

  function bind({ roomId, key, seq }) {
    const room = current();
    if (!room || room.id !== roomId || !Number.isSafeInteger(seq) || seq <= generation) return false;
    generation = seq;
    clear();
    if (!key || state.shuttingDown) return true;
    if (!room.allowHighlight) {
      sendEvent('highlight.result', { roomId, result: 'unavailable' });
      return true;
    }
    if (typeof key !== 'string' || key.length > 32 || !/^(?:(?:Ctrl|Alt|Shift)\+)*(?:[A-Z0-9]|F(?:[1-9]|1[0-2])|Delete|Backspace|Space|Insert|Home|End|PageUp|PageDown|[-=,./;'\[\]\\\x60])$/.test(key) ||
        !(/(?:Ctrl|Alt)\+/.test(key) || /(?:^|\+)F\d+$/.test(key))) return false;
    const token = { key, lastDown: -Infinity };
    try {
      if (!ctx.electron.globalShortcut.register(key, async () => {
        if (shortcut !== token || !live(room)) return;
        const t = now();
        const repeated = t - token.lastDown < 1200;
        token.lastDown = t;
        if (repeated) return;
        const result = await cut(roomId);
        if (current() === room && result !== 'busy') sendEvent('highlight.result', { roomId, result });
      })) return false;
      shortcut = token;
      return true;
    } catch { return false; }
  }
  return { clear, bind, cut };
}
module.exports = { highlights };
