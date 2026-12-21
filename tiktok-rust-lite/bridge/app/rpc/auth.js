'use strict';

const ipcBrowser = require('../protocol/ipc_browser.js');

module.exports = function createAuthRpcHandlers(ctx) {
  const {
    BrowserWindow,
    QR_ASSURANCE_DOMAINS,
    buildAuthStatus,
    generateClientSecret,
    http,
    https,
    injectClientSecretIntoQrUrl,
    liveIm,
    path,
    qrStatusPriority,
    session,
    state,
    syncSessionCookiesAcrossDomains,
    ttFetchJson,
    ttFetchWithMeta,
  } = ctx;

  const { webcastBaseUrl, regionalWebcastBaseUrl } = state;

  return {
  'auth.getStatus': async () => buildAuthStatus(),

  'auth.logout': async () => {
    liveIm.stop();
    // Only the account uses the default session. Browser overlays keep their own storage.
    const def = session.defaultSession;
    state.recentPassportSetCookies = [];
    state.avatarCache?.clear();
    const cookies = await def.cookies.get({});
    await Promise.allSettled(cookies.map(c => {
      const host = (c.domain || 'www.tiktok.com').replace(/^\./, '');
      return def.cookies.remove(`https://${host}${c.path || '/'}`, c.name);
    }));
    // Individual removals may miss a cookie variant; the full wipe and read-back are authoritative.
    const cleared = await Promise.allSettled([
      def.clearStorageData({
        storages: [
          'cookies', 'filesystem', 'indexdb', 'localstorage', 'shadercache',
          'websql', 'serviceworkers', 'cachestorage',
        ],
      }),
      def.clearAuthCache(),
      def.clearCache(),
    ]);
    await def.cookies.flushStore();
    const remaining = await def.cookies.get({});
    state.recentPassportSetCookies = [];
    if (remaining.length || cleared.some(result => result.status === 'rejected')) {
      throw new Error('Account storage could not be cleared completely. Please retry sign out.');
    }
    state.userRegion = '';
    state.webcastBaseUrl = webcastBaseUrl;
    state.regionalWebcastBaseUrl = regionalWebcastBaseUrl;
    return { loggedIn: false };
  },

  'auth.importCookies': async (params) => {
    const list = Array.isArray(params.cookies) ? params.cookies : [];
    let imported = 0;
    for (const c of list) {
      if (!c || !c.name || !c.value) continue;
      const domain = c.domain || '.tiktok.com';
      const cleanHost = domain.startsWith('.') ? domain.slice(1) : domain;
      const url = `https://${cleanHost}${c.path || '/'}`;
      await session.defaultSession.cookies
        .set({
          url,
          name: String(c.name),
          value: String(c.value),
          domain,
          path: c.path || '/',
          secure: c.secure !== false,
          sameSite: 'no_restriction',
          httpOnly: Boolean(c.httpOnly),
        })
        .catch(() => {});
      imported++;
    }
    await syncSessionCookiesAcrossDomains();
    return { imported };
  },

  'auth.getQrCode': async () => {
    state.recentPassportSetCookies = [];
    const clientSecret = generateClientSecret(8);
    const nextParam = encodeURIComponent('https://www.tiktok.com');

    const endpoints = [
      `https://api16-normal-c-alisg.tiktokv.com/passport/web/get_qrcode/?next=${nextParam}&service=${nextParam}`,
      `https://api.tiktokv.com/passport/web/get_qrcode/?next=${nextParam}&service=${nextParam}`,
      `https://www.tiktok.com/passport/web/get_qrcode/?next=${nextParam}`,
    ];

    let lastRes = null;
    for (const ep of endpoints) {
      try {
        const res = await ttFetchJson(ep, { skipDispatch: true });
        lastRes = res;
        const data = res && res.data;
        if (data && data.token && (data.qrcode_index_url || data.qrcode)) {
          const qrUrl = data.qrcode_index_url
            ? injectClientSecretIntoQrUrl(data.qrcode_index_url, clientSecret)
            : '';
          const rawQrcode = String(data.qrcode || '');
          const qrPngBase64 =
            rawQrcode && !rawQrcode.startsWith('http') ? rawQrcode : '';
          return {
            message: res.message || 'success',
            data: {
              ...data,
              token: String(data.token),
              clientSecret,
              qrcode_index_url: qrUrl,
              qrPngBase64,
            },
          };
        }
      } catch {}
    }
    return lastRes || { message: 'error', data: {} };
  },

  'auth.checkQrConnect': async (params) => {
    const token = encodeURIComponent(String(params.token || ''));
    const clientSecret = String(params.clientSecret || '');
    const nextParam = encodeURIComponent('https://www.tiktok.com');

    // Poll all 3 global regional Passport clusters concurrently (matching checkQRCodeStateAcrossDomains in main.041f3e00.js)
    const domainChecks = await Promise.all(
      QR_ASSURANCE_DOMAINS.map(async (domain) => {
        const paths = [
          `/passport/web/check_qrconnect/?token=${token}&next=${nextParam}&service=${nextParam}&multi_login=1`,
          `/passport/mobile/check_qrconnect/?token=${token}&service=${nextParam}&multi_login=1`,
        ];
        let bestForDomain = { domain, status: '', data: {}, setCookies: [] };
        for (const p of paths) {
          try {
            const { json, setCookies } = await ttFetchWithMeta(`https://${domain}${p}`, {
              skipDispatch: true,
            });
            const data = (json && json.data) || {};
            const st = String(data.status || '');
            if (qrStatusPriority(st) > qrStatusPriority(bestForDomain.status)) {
              bestForDomain = { domain, status: st, data, setCookies };
            }
            if (st === 'confirmed' || st === 'scanned') break;
          } catch {}
        }
        return bestForDomain;
      })
    );

    const exactSecretMatch = clientSecret
      ? domainChecks.find(
          (item) =>
            item.data &&
            item.data.client_secret === clientSecret &&
            qrStatusPriority(item.status) >= 4
        )
      : null;

    const winner =
      exactSecretMatch ||
      domainChecks.reduce((acc, cur) =>
        qrStatusPriority(cur.status) > qrStatusPriority(acc.status) ? cur : acc
      );

    if (winner.status === 'confirmed') {
      const extraCookies = [...(winner.setCookies || [])];

      // Follow redirect_url if provided by Passport to collect any additional web session cookies
      if (winner.data && typeof winner.data.redirect_url === 'string' && winner.data.redirect_url.startsWith('http')) {
        try {
          const redir = await ttFetchWithMeta(winner.data.redirect_url, { skipDispatch: true });
          if (Array.isArray(redir.setCookies)) {
            extraCookies.push(...redir.setCookies);
          }
        } catch {}
      }

      await syncSessionCookiesAcrossDomains(extraCookies);
      const auth = await buildAuthStatus();
      return {
        message: 'success',
        data: {
          ...winner.data,
          status: 'confirmed',
          domain: winner.domain,
        },
        auth,
      };
    }

    return {
      message: 'success',
      data: {
        ...(winner.data || {}),
        status: winner.status || 'new',
        domain: winner.domain,
      },
    };
  },

  'auth.openBrowserLogin': async () => {
    return new Promise((resolve) => {
      const win = new BrowserWindow({
        width: 480,
        height: 680,
        title: 'TikTok Account Login - TikTok Rust Lite',
        autoHideMenuBar: true,
        webPreferences: {
          nodeIntegration: false,
          contextIsolation: true,
        },
      });
      let finished = false;
      let polling = false;
      const checkInterval = setInterval(async () => {
        if (finished || polling) return;
        polling = true;
        try {
          const results = await Promise.allSettled(
            ['sessionid', 'sessionid_ss', 'sid_tt'].map(name => session.defaultSession.cookies.get({ name }))
          );
          if (finished || !results.some(r => r.status === 'fulfilled' && r.value.length > 0)) return;
          finished = true;
          clearInterval(checkInterval);
          let synced = false;
          try {
            await syncSessionCookiesAcrossDomains();
            synced = true;
          } finally {
            try {
              if (!win.isDestroyed()) win.destroy();
            } finally {
              resolve({ loggedIn: synced });
            }
          }
        } catch (err) {
          // A transient lookup failure can be retried. Never log cookie contents.
          ctx.debugBridgeCatch?.('auth.browserLogin', new Error(err?.name || 'Login error'));
        } finally {
          polling = false;
        }
      }, 1000);

      win.on('closed', () => {
        clearInterval(checkInterval);
        if (!finished) {
          finished = true;
          resolve({ loggedIn: false });
        }
      });
      win.loadURL('https://www.tiktok.com/login');
    });
  },

  'auth.openAppealPage': async (params = {}) => {
    const targetUrl = ipcBrowser.resolveTikTokAppealUrl(params && params.url);
    const defSession = session && session.defaultSession ? session.defaultSession : undefined;
    if (defSession && typeof defSession.setPermissionRequestHandler === 'function') {
      defSession.setPermissionRequestHandler((_wc, _perm, cb) => cb(false));
    }
    if (defSession && typeof defSession.setPermissionCheckHandler === 'function') {
      defSession.setPermissionCheckHandler(() => false);
    }
    if (typeof syncSessionCookiesAcrossDomains === 'function') {
      await syncSessionCookiesAcrossDomains().catch(() => {});
    }

    const win = new BrowserWindow({
      show: true,
      width: 1080,
      height: 760,
      autoHideMenuBar: true,
      title: 'TikTok LIVE Center — Appeal',
      webPreferences: {
        session: defSession,
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
      },
    });

    if (state && typeof state === 'object') {
      if (!(state.appealWindows instanceof Set)) {
        state.appealWindows = new Set();
      }
      state.appealWindows.add(win);
    }

    if (typeof win.on === 'function') {
      win.on('closed', () => {
        if (state && state.appealWindows instanceof Set) {
          state.appealWindows.delete(win);
        }
      });
    }

    if (win.webContents) {
      if (typeof win.webContents.setWindowOpenHandler === 'function') {
        win.webContents.setWindowOpenHandler(({ url: popupUrl } = {}) => {
          if (ipcBrowser.isAllowedBrowserNavigationUrl(popupUrl)) {
            if (typeof win.isDestroyed !== 'function' || !win.isDestroyed()) {
              Promise.resolve(win.loadURL(popupUrl)).catch(() => {});
            }
          }
          return { action: 'deny' };
        });
      }
      if (typeof win.webContents.on === 'function') {
        const guardNavigation = (event, navUrl) => {
          if (!ipcBrowser.isAllowedBrowserNavigationUrl(navUrl)) {
            if (event && typeof event.preventDefault === 'function') {
              event.preventDefault();
            }
          }
        };
        win.webContents.on('will-navigate', guardNavigation);
        win.webContents.on('will-redirect', guardNavigation);
      }
    }

    Promise.resolve(win.loadURL(targetUrl)).catch(() => {});
    return { ok: true, url: targetUrl };
  },

  };
};
