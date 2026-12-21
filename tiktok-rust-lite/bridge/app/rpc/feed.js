'use strict';

module.exports = function createFeedRpcHandlers(ctx) {
  const {
    BrowserWindow,
    buildRoomChatPayload,
    detectAvatarImageMime,
    fetchRawCdnBinary,
    fetchRawHttpsBinary,
    isSupportedRawAvatarBuffer,
    liveIm,
    nativeImage,
    redactUrl,
    selectPreferredImageUrl,
    sendEvent,
    state,
    syncSessionCookiesAcrossDomains,
    ttFetchJson,
  } = ctx;

  let avatarDecodeChain = Promise.resolve();
  let avatarWarnCount = 0;
  let decoderIdleTimer = null;

  function canonicalAvatarKey(rawUrl) {
    const s = String(rawUrl || '').trim();
    const q = s.indexOf('?');
    return q === -1 ? s : s.slice(0, q);
  }

  function rememberAvatar(url, data) {
    // Raw fallback images can be much larger than a 64px PNG. Limit both
    // encoded bytes and entries, storing by canonical query-stripped URL so
    // rotating signed CDN tokens reuse one slot without doubling entries.
    const limit = 2 * 1024 * 1024;
    if (data.length > limit) return;
    const cache = state.avatarCache;
    const key = canonicalAvatarKey(url) || url;
    cache.set(key, data);
    let size = 0;
    for (const value of cache.values()) size += value.length;
    while (cache.size > 96 || size > limit) {
      const oldest = cache.keys().next().value;
      size -= cache.get(oldest).length;
      cache.delete(oldest);
    }
  }

  async function ensureAvatarDecoderWindow() {
    if (typeof BrowserWindow !== 'function') return null;
    if (state.avatarDecoderWin && !state.avatarDecoderWin.isDestroyed()) {
      return state.avatarDecoderWin;
    }
    const win = new BrowserWindow({
      show: false,
      width: 64,
      height: 64,
      useContentSize: true,
      skipTaskbar: true,
      frame: false,
      webPreferences: {
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        offscreen: true,
        backgroundThrottling: false,
      },
    });
    win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    win.on('closed', () => {
      if (state.avatarDecoderWin === win) {
        state.avatarDecoderWin = null;
      }
    });
    await win.loadURL('data:text/html;charset=utf-8,<!doctype html><canvas id="c" width="64" height="64"></canvas>');
    win.webContents.on('will-navigate', (e) => e.preventDefault());
    state.avatarDecoderWin = win;
    return win;
  }

  // Uses Chromium's built-in image decoder (WebP including animated/VP8X, AVIF, GIF, BMP, PNG, JPEG)
  // to center-crop and rasterize any TikTok CDN avatar into a clean 64x64 PNG.
  function decodeAvatarViaChromium(bodyBuffer, mime) {
    const task = async () => {
      clearTimeout(decoderIdleTimer);
      const win = await ensureAvatarDecoderWindow();
      if (!win || win.isDestroyed()) return '';
      const b64 = bodyBuffer.toString('base64');
      const safeMime = String(mime || 'image/webp').replace(/[^a-z0-9/+-]/gi, '');
      const script = `
        (async () => {
          const bin = atob(${JSON.stringify(b64)});
          const arr = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
          const blob = new Blob([arr], { type: ${JSON.stringify(safeMime)} });
          const canvas = document.getElementById('c');
          const c2d = canvas.getContext('2d');
          const drawSquare = (src, w, h) => {
            if (!w || !h) return '';
            const side = Math.min(w, h);
            const sx = Math.floor((w - side) / 2);
            const sy = Math.floor((h - side) / 2);
            c2d.clearRect(0, 0, 64, 64);
            c2d.drawImage(src, sx, sy, side, side, 0, 0, 64, 64);
            const dataUrl = canvas.toDataURL('image/png');
            return dataUrl.startsWith('data:image/png;base64,') ? dataUrl.slice(22) : '';
          };
          try {
            const bmp = await createImageBitmap(blob);
            try {
              return drawSquare(bmp, bmp.width || 0, bmp.height || 0);
            } finally {
              bmp.close();
            }
          } catch {
            const objUrl = URL.createObjectURL(blob);
            try {
              const img = await new Promise((resolve, reject) => {
                const el = new Image();
                el.onload = () => resolve(el);
                el.onerror = () => reject(new Error('img decode failed'));
                el.src = objUrl;
              });
              return drawSquare(img, img.naturalWidth || 0, img.naturalHeight || 0);
            } finally {
              URL.revokeObjectURL(objUrl);
            }
          }
        })()
      `;
      let timer = null;
      try {
        const out = await Promise.race([
          win.webContents.executeJavaScript(script, true),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error('avatar decode timeout')), 2500);
          }),
        ]);
        return typeof out === 'string' && out.length > 0 ? out : '';
      } catch (err) {
        if (err && String(err.message || err).includes('timeout') && state.avatarDecoderWin === win) {
          try {
            if (!win.isDestroyed()) win.destroy();
          } catch {
            // Best-effort reset of wedged offscreen avatar decoder window.
          }
          state.avatarDecoderWin = null;
        }
        return '';
      } finally {
        if (timer) clearTimeout(timer);
        if (state.avatarDecoderWin === win) {
          decoderIdleTimer = setTimeout(() => {
            if (state.avatarDecoderWin !== win) return;
            state.avatarDecoderWin = null;
            if (!win.isDestroyed()) win.destroy();
          }, 30000);
          decoderIdleTimer.unref?.();
        }
      }
    };

    const run = avatarDecodeChain.then(task, task);
    avatarDecodeChain = run.then(
      () => {},
      () => {}
    );
    return run;
  }

  return {
  'im.start': async (params) => {
    return liveIm.start(params && params.roomId);
  },

  'im.stop': async () => {
    liveIm.stop();
    return { ok: true };
  },

  'webcast.getGifts': async ({ roomId = '' } = {}) => {
    const url = new URL('/webcast/gift/list/', state.webcastBaseUrl);
    url.searchParams.set('room_id', String(roomId || '0'));
    const response = await ttFetchJson(url.href, { timeoutMs: 12000 });
    if (Number(response?.status_code) !== 0 || !Array.isArray(response.data?.gifts)) {
      throw new Error('TikTok Gift catalog unavailable');
    }
    const gifts = new Map();
    for (const g of response.data.gifts) {
      const id = String(g?.id_str || g?.id || '').trim();
      const name = String(g?.name || '').trim();
      if (!/^\d+$/.test(id) || id === '0' || !name || gifts.has(id)) continue;
      const price = Number(g.diamond_count ?? g.diamondCount);
      gifts.set(id, { id, name, coins: Number.isSafeInteger(price) && price >= 0 ? price : 0,
        icon: selectPreferredImageUrl(g.image, g.icon, g.gift_image) });
    }
    return [...gifts.values()].sort((a,b) => a.coins - b.coins);
  },

  'im.fetchAvatar': async (params) => {
    const rawPrimary = String((params && params.url) || '').trim();
    const rawFallbacks = Array.isArray(params && params.fallbackUrls) ? params.fallbackUrls : [];
    const candidateUrls = [];
    const seenCandidates = new Set();

    for (const raw of [rawPrimary, ...rawFallbacks]) {
      let u = String(raw || '').trim();
      if (/^http:\/\//i.test(u)) {
        u = 'https://' + u.slice(7);
      }
      if (!/^https:\/\//i.test(u) || u.length > 2048 || seenCandidates.has(u)) continue;
      try {
        const parsed = new URL(u);
        const host = parsed.hostname.toLowerCase();
        if (
          !host ||
          host === 'localhost' ||
          host.endsWith('.local') ||
          /^(127\.|10\.|192\.168\.|169\.254\.|0\.|\[::1\])/.test(host)
        ) {
          continue;
        }
        seenCandidates.add(u);
        candidateUrls.push(u);
        if (candidateUrls.length >= 6) break;
      } catch {
        // Ignore malformed candidate URLs.
      }
    }

    if (candidateUrls.length === 0) {
      return { ok: false, error: 'invalid url' };
    }

    if (!state.avatarCache) {
      state.avatarCache = new Map();
    }
    for (const u of candidateUrls) {
      const cached = state.avatarCache.get(u) || state.avatarCache.get(canonicalAvatarKey(u));
      if (cached) {
        return { ok: true, pngBase64: cached };
      }
    }

    let lastErr = 'avatar fetch failed';
    let lastMime = '';
    for (const candidateUrl of candidateUrls) {
      try {
        let fetched = null;
        try {
          fetched = await fetchRawHttpsBinary(candidateUrl, 4000);
        } catch {
          fetched = null;
        }
        if (!fetched || fetched.status >= 400 || !fetched.bodyBuffer || fetched.bodyBuffer.length === 0) {
          try {
            fetched = await fetchRawCdnBinary(candidateUrl, 4000);
          } catch (netErr) {
            lastErr = netErr instanceof Error ? netErr.message : String(netErr);
            continue;
          }
        }
        const { bodyBuffer, status } = fetched || {};
        if (status >= 400 || !bodyBuffer || bodyBuffer.length === 0 || bodyBuffer.length > 2 * 1024 * 1024) {
          lastErr = `http ${status || 0}`;
          continue;
        }
        const detectedMime = detectAvatarImageMime(bodyBuffer);
        lastMime = detectedMime || 'unknown';

        // 1. Fast path: Electron nativeImage handles PNG/JPEG in <1ms.
        let encodedBase64 = '';
        try {
          const img = nativeImage.createFromBuffer(bodyBuffer);
          if (img && !img.isEmpty()) {
            const sz = img.getSize();
            const side = Math.min(sz.width || 0, sz.height || 0);
            const cropped =
              side > 0 && sz.width !== sz.height
                ? img.crop({
                    x: Math.floor(((sz.width || side) - side) / 2),
                    y: Math.floor(((sz.height || side) - side) / 2),
                    width: side,
                    height: side,
                  })
                : img;
            const resized = cropped.resize({ width: 64, height: 64, quality: 'good' });
            const pngBuf = resized.toPNG();
            if (pngBuf && pngBuf.length > 0) {
              encodedBase64 = pngBuf.toString('base64');
            }
          }
        } catch {
          // Fall through to Chromium canvas / raw decoder for WebP, AVIF, GIF, etc.
        }

        // 2. Universal Chromium canvas decoder: handles WebP (including animated/VP8X), AVIF, GIF, BMP.
        if (
          !encodedBase64 &&
          detectedMime &&
          detectedMime !== 'image/heic'
        ) {
          try {
            encodedBase64 = await decodeAvatarViaChromium(bodyBuffer, detectedMime);
          } catch {
            encodedBase64 = '';
          }
        }

        // 3. Raw passthrough fallback for headless/non-Electron environments (PNG/JPEG/WebP).
        if (!encodedBase64) {
          if (!isSupportedRawAvatarBuffer(bodyBuffer)) {
            lastErr = `unsupported image (${lastMime})`;
            continue;
          }
          encodedBase64 = bodyBuffer.toString('base64');
        }

        rememberAvatar(candidateUrl, encodedBase64);
        if (candidateUrls[0] && candidateUrls[0] !== candidateUrl) {
          rememberAvatar(candidateUrls[0], encodedBase64);
        }
        return { ok: true, pngBase64: encodedBase64 };
      } catch (err) {
        lastErr = err instanceof Error ? err.message : String(err);
      }
    }
    if (avatarWarnCount < 5 && typeof sendEvent === 'function') {
      avatarWarnCount += 1;
      sendEvent('bridge.warn', {
        stage: 'im.fetchAvatar',
        url: typeof redactUrl === 'function' ? redactUrl(candidateUrls[0]) : '',
        mime: lastMime,
        message: lastErr,
      });
    }
    return { ok: false, error: lastErr };
  },

  // Exact port of TikTok LIVE Studio 1.41.2 static/js/36399.62a12b47.js (/webcast/room/chat/)
  'im.sendChat': async (params) => {
    const payload = buildRoomChatPayload({
      roomId: params && params.roomId,
      content: params && params.content,
    });
    await syncSessionCookiesAcrossDomains();
    const hosts = Array.from(
      new Set([state.webcastBaseUrl, 'https://webcast.tiktokv.com', state.regionalWebcastBaseUrl])
    ).filter(Boolean);
    let resp = null;
    let lastErr = null;
    for (const host of hosts) {
      try {
        resp = await ttFetchJson(`${host}/webcast/room/chat/`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json;charset=UTF-8' },
          body: JSON.stringify(payload),
        });
        if (Number(resp && resp.status_code) === 0) {
          state.webcastBaseUrl = host;
          break;
        }
      } catch (err) {
        lastErr = err;
      }
    }
    if (!resp && lastErr) throw lastErr;
    const statusCode = Number(resp && resp.status_code);
    const ok = statusCode === 0;
    const msgId = String((resp && resp.data && (resp.data.msg_id || resp.data.id)) || '');
    const errMsg =
      (!ok &&
        String(
          (resp && resp.data && (resp.data.prompts || resp.data.message)) ||
            (resp && resp.message) ||
            (lastErr instanceof Error ? lastErr.message : lastErr) ||
            `Failed to send chat (code ${Number.isFinite(statusCode) ? statusCode : -1})`
        )) ||
      '';
    return { ok, msgId, statusCode, error: errMsg };
  },

  };
};
