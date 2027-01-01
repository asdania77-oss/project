'use strict';

module.exports = function createNetAuthRuntime(ctx) {
  const {
    AUTH_COOKIE_NAMES,
    MSSDK_DISPATCH_URL,
    SYNC_COOKIE_DOMAINS,
    TIKTOK_STUDIO_AID,
    WIN32_METASEC_LICENSE,
    app,
    crypto,
    debugBridgeCatch,
    electron,
    fs,
    http,
    https,
    path,
    sanitizeBrowserUserAgent,
    selectPreferredImageUrl,
    sendEvent,
    session,
    state,
    userDataDir,
  } = ctx;

function loadOrCreateDeviceIds() {
  const idFile = path.join(userDataDir, 'ttl_device_identity.json');
  try {
    if (fs.existsSync(idFile)) {
      const saved = JSON.parse(fs.readFileSync(idFile, 'utf8'));
      if (saved.deviceId && saved.installId) {
        state.deviceId = String(saved.deviceId);
        state.installId = String(saved.installId);
        return;
      }
    }
  } catch (err) {
    debugBridgeCatch('loadOrCreateDeviceIds', err);
  }
  const randDigits = () =>
    '73' + Array.from(crypto.randomBytes(17), (b) => String(b % 10)).join('');
  state.deviceId = randDigits();
  state.installId = randDigits();
  fs.writeFileSync(
    idFile,
    JSON.stringify({ deviceId: state.deviceId, installId: state.installId }, null, 2)
  );
}


function installPassportWebRequestHooks() {
  const filter = {
    urls: [
      '*://*.tiktok.com/*',
      '*://*.tiktokv.com/*',
      '*://*.tiktokv.us/*',
      '*://*.tiktokv.eu/*',
      '*://*.ttapis.com/*',
      '*://*.tiktokw.us/*',
      '*://*.tiktokw.eu/*',
    ],
  };

  session.defaultSession.webRequest.onBeforeSendHeaders(filter, (details, callback) => {
    const headers = { ...(details.requestHeaders || {}) };
    if (details.url.includes('/passport/')) {
      const hasReferer = Object.keys(headers).some((k) => k.toLowerCase() === 'referer');
      if (!hasReferer) {
        headers.Referer = 'https://www.tiktok.com/ucenter_web/live_studio/login';
      }
      const cookieEntry = Object.entries(headers).find(([k]) => k.toLowerCase() === 'cookie');
      if (cookieEntry && cookieEntry[1]) {
        const cookieMap = {};
        for (const part of String(cookieEntry[1]).split(';')) {
          const eq = part.indexOf('=');
          if (eq > 0) {
            cookieMap[part.slice(0, eq).trim()] = part.slice(eq + 1).trim();
          }
        }
        const csrf = cookieMap.passport_csrf_token || cookieMap.passport_csrf_token_default || '';
        if (csrf && !headers['x-tt-passport-csrf-token']) {
          headers['x-tt-passport-csrf-token'] = csrf;
        }
      }
    }
    callback({ cancel: false, requestHeaders: headers });
  });

  session.defaultSession.webRequest.onHeadersReceived(filter, (details, callback) => {
    const respHeaders = { ...(details.responseHeaders || {}) };
    if (details.url.includes('/passport/')) {
      const isGetQr =
        details.url.includes('/passport/web/get_qrcode/') ||
        details.url.includes('/passport/mobile/get_qrcode/');

      for (const key of Object.keys(respHeaders)) {
        if (key.toLowerCase() === 'set-cookie' && Array.isArray(respHeaders[key])) {
          const rewritten = [];
          for (const rawCookie of respHeaders[key]) {
            if (!rawCookie) continue;
            // Matching LWo rule in main-bundle.js: drop pre-login store-idc on get_qrcode so QR polling never misroutes
            if (isGetQr && (rawCookie.includes('store-idc=') || rawCookie.includes('tt-target-idc='))) {
              continue;
            }
            state.recentPassportSetCookies.push(rawCookie);
            if (state.recentPassportSetCookies.length > 60) {
              state.recentPassportSetCookies.shift();
            }
            let fixed = rawCookie;
            if (!/samesite=none/i.test(fixed)) {
              fixed = /;\s*secure/i.test(fixed)
                ? `${fixed}; SameSite=None`
                : `${fixed}; Secure; SameSite=None`;
            }
            rewritten.push(fixed);
          }
          respHeaders[key] = rewritten;
        }
      }
    }
    callback({ cancel: false, responseHeaders: respHeaders });
  });
}

function parseSetCookieLine(line) {
  if (!line || typeof line !== 'string') return null;
  const segments = line.split(';').map((s) => s.trim());
  const firstEq = segments[0].indexOf('=');
  if (firstEq <= 0) return null;
  const name = segments[0].slice(0, firstEq).trim();
  const value = segments[0].slice(firstEq + 1).trim();
  if (!name || !value || value === 'deleted') return null;
  let httpOnly = false;
  let expirationDate = Math.floor(Date.now() / 1000) + 60 * 86400;
  for (let i = 1; i < segments.length; i++) {
    const seg = segments[i];
    if (/^httponly$/i.test(seg)) httpOnly = true;
    if (/^max-age=/i.test(seg)) {
      const sec = Number(seg.split('=')[1]);
      if (Number.isFinite(sec) && sec > 0) {
        expirationDate = Math.floor(Date.now() / 1000) + sec;
      }
    }
  }
  return { name, value, httpOnly, expirationDate };
}

// Mirrors session cookies across all TikTok Web & API domains (exact port of CD / syncSessionInfo in main-bundle.js)
async function syncSessionCookiesAcrossDomains(extraRawCookieLines = []) {
  const existing = await session.defaultSession.cookies.get({});
  const mergedByName = new Map();

  for (const c of existing) {
    if (c && c.name && c.value && AUTH_COOKIE_NAMES.has(c.name)) {
      mergedByName.set(c.name, {
        name: c.name,
        value: c.value,
        httpOnly: Boolean(c.httpOnly),
        expirationDate:
          c.expirationDate || Math.floor(Date.now() / 1000) + 60 * 86400,
      });
    }
  }

  for (const rawLine of [...state.recentPassportSetCookies, ...extraRawCookieLines]) {
    const parsed = parseSetCookieLine(rawLine);
    if (parsed && AUTH_COOKIE_NAMES.has(parsed.name)) {
      mergedByName.set(parsed.name, parsed);
    }
  }

  // Synthesize sessionid from sessionid_ss when mobile/regional passport returns sessionid_ss (matching CD in main-bundle.js)
  if (!mergedByName.has('sessionid') && mergedByName.has('sessionid_ss')) {
    const ss = mergedByName.get('sessionid_ss');
    mergedByName.set('sessionid', { ...ss, name: 'sessionid' });
  }
  if (!mergedByName.has('uid_tt') && mergedByName.has('uid_tt_ss')) {
    const uss = mergedByName.get('uid_tt_ss');
    mergedByName.set('uid_tt', { ...uss, name: 'uid_tt' });
  }

  const countryCookie = mergedByName.get('store-country-code');
  if (countryCookie && countryCookie.value) {
    state.userRegion = String(countryCookie.value).trim().toUpperCase();
  }

  const idcCookie = mergedByName.get('store-idc') || mergedByName.get('tt-target-idc');
  if (idcCookie && idcCookie.value) {
    const idc = idcCookie.value.toLowerCase();
    if (idc.includes('useast') || idc.includes('maliva') || idc.includes('us')) {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-c-useast1a.tiktokv.com';
    } else if (idc.includes('eu') || idc.includes('no1a') || idc.includes('ie')) {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-no1a.tiktokv.eu';
    } else {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-c-alisg.tiktokv.com';
    }
  }

  const items = Array.from(mergedByName.values());
  for (const domain of SYNC_COOKIE_DOMAINS) {
    const host = domain.startsWith('.') ? `www${domain}` : domain;
    const tasks = items.map((c) =>
      session.defaultSession.cookies
        .set({
          url: `https://${host}/`,
          domain,
          path: '/',
          name: c.name,
          value: c.value,
          httpOnly: c.httpOnly,
          secure: true,
          sameSite: 'no_restriction',
          expirationDate: c.expirationDate,
        })
        .catch((err) => debugBridgeCatch('syncSessionCookies.set', err))
    );
    await Promise.all(tasks);
  }
  await session.defaultSession.cookies
    .flushStore()
    .catch((err) => debugBridgeCatch('syncSessionCookies.flushStore', err));
  await refreshMetaSecDomain().catch((err) => debugBridgeCatch('refreshMetaSecDomain', err));
}

async function refreshMetaSecDomain() {
  if (!electron.metaSecOV || typeof electron.metaSecOV.setParams !== 'function') {
    return;
  }
  let domain = MSSDK_DISPATCH_URL;
  if (state.ttnetReady && electron.ttnet && typeof electron.ttnet.urlDispatch === 'function') {
    try {
      const disp = await electron.ttnet.urlDispatch(MSSDK_DISPATCH_URL);
      if (disp && disp.finalURL) domain = disp.finalURL;
    } catch (err) {
      debugBridgeCatch('refreshMetaSecDomain.urlDispatch', err);
    }
  }
  await electron.metaSecOV.setParams({
    appID: String(TIKTOK_STUDIO_AID),
    license: WIN32_METASEC_LICENSE,
    deviceID: state.deviceId,
    clientType: 0,
    bdeviceID: '',
    installID: state.installId,
    ovRegionType: 0,
    channel: 'studio',
    sessionID: '',
    domain,
  });
}

function getInstalledStudioVersion() {
  const candidates = [
    typeof app.getVersion === 'function' ? app.getVersion() : '',
    process.env.TTL_TIKTOK_VERSION || '',
  ];
  for (const raw of candidates) {
    const m = /^\d+\.\d+\.\d+/.exec(String(raw || '').trim());
    if (m) return m[0];
  }
  return '1.41.2';
}

function initTtnetBeforeReady() {
  loadOrCreateDeviceIds();

  const exeDir = path.dirname(app.getPath('exe'));
  const ttnetJsonPath = path.join(exeDir, 'ttnet.json');

  if (electron.ttnet && fs.existsSync(ttnetJsonPath)) {
    try {
      const bootCfg = JSON.parse(fs.readFileSync(ttnetJsonPath, 'utf8'));
      const pkgVersion = getInstalledStudioVersion();
      bootCfg.persistParams = true;
      bootCfg.enableCheckResult = false;
      bootCfg.enableModifyMode = true;
      if (bootCfg.ttnetParams) {
        bootCfg.ttnetParams.deviceID = state.deviceId;
        bootCfg.ttnetParams.versionCode = pkgVersion;
        bootCfg.ttnetParams.devicePlatform = 'windows';
      }
      try {
        fs.writeFileSync(ttnetJsonPath, JSON.stringify(bootCfg, null, 2), 'utf8');
      } catch (err) {
        debugBridgeCatch('initTtnetBeforeReady.writeTtnetJson', err);
      }
      electron.ttnet.startWithParams(bootCfg);
      state.ttnetReady = true;
    } catch (err) {
      sendEvent('bridge.warn', { stage: 'ttnet', message: String(err) });
    }
  }
}

async function initTtnetAndMetaSec() {
  if (!state.deviceId) {
    initTtnetBeforeReady();
  }
  installPassportWebRequestHooks();

  if (electron.metaSecOV && typeof electron.metaSecOV.init === 'function') {
    try {
      let domain = MSSDK_DISPATCH_URL;
      if (state.ttnetReady && typeof electron.ttnet.urlDispatch === 'function') {
        try {
          const disp = await electron.ttnet.urlDispatch(MSSDK_DISPATCH_URL);
          if (disp && disp.finalURL) domain = disp.finalURL;
        } catch (err) {
          debugBridgeCatch('initTtnetAndMetaSec.urlDispatch', err);
        }
      }
      const res = await electron.metaSecOV.init({
        appID: String(TIKTOK_STUDIO_AID),
        license: WIN32_METASEC_LICENSE,
        deviceID: state.deviceId,
        clientType: 0,
        bdeviceID: '',
        installID: state.installId,
        ovRegionType: 0,
        channel: 'studio',
        sessionID: '',
        domain,
        ttnetWithMetaSec: true,
      });
      state.metaSecReady = Boolean(res);
    } catch (err) {
      sendEvent('bridge.warn', { stage: 'metaSecOV', message: String(err) });
    }
  }
}

function getPrimaryScreenSize() {
  try {
    if (electron.screen && typeof electron.screen.getPrimaryDisplay === 'function') {
      const disp = electron.screen.getPrimaryDisplay();
      if (disp && disp.size && disp.size.width > 0 && disp.size.height > 0) {
        return { width: disp.size.width, height: disp.size.height };
      }
    }
  } catch (err) {
    debugBridgeCatch('getPrimaryScreenSize', err);
  }
  return { width: 1920, height: 1080 };
}

function sendElectronNetRequest(urlStr, method, headers, bodyStr, timeoutMs = 45000, rejectRedirect = false) {
  return new Promise((resolve, reject) => {
    const req = electron.net.request({
      url: urlStr,
      method,
      session: session.defaultSession,
      credentials: 'include',
      redirect: rejectRedirect ? 'error' : 'follow',
    });

    for (const [k, v] of Object.entries(headers)) {
      if (v !== undefined && v !== null && String(v).length > 0) {
        req.setHeader(k, String(v));
      }
    }

    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try {
          req.abort();
        } catch {
          // Best-effort abort on timed-out Electron net request.
        }
        reject(new Error(`TTNet request timed out after ${timeoutMs}ms: ${urlStr}`));
      }
    }, timeoutMs);

    req.on('response', (resp) => {
      const chunks = [];
      resp.on('data', (chunk) => {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
      });
      resp.on('error', (err) => {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          reject(err);
        }
      });
      resp.on('end', () => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        const rawHeaders = resp.headers || {};
        const setCookieRaw = rawHeaders['set-cookie'] || rawHeaders['Set-Cookie'] || [];
        const setCookies = Array.isArray(setCookieRaw)
          ? setCookieRaw
          : setCookieRaw
            ? [String(setCookieRaw)]
            : [];
        const bodyBuffer = Buffer.concat(chunks);
        const text = bodyBuffer.toString('utf8').replace(/^\uFEFF/, '');
        resolve({
          text,
          bodyBuffer,
          setCookies,
          status: resp.statusCode || 200,
          headers: rawHeaders,
        });
      });
    });

    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(err);
      }
    });

    if (bodyStr !== undefined && bodyStr !== null && bodyStr.length > 0) {
      req.end(Buffer.isBuffer(bodyStr) ? bodyStr : Buffer.from(String(bodyStr), 'utf8'));
    } else {
      req.end();
    }
  });
}

// Exact port of NX + Vvr + jvr + uEe request pipeline from TikTok LIVE Studio 1.41.2 main-bundle.js
async function ttFetchWithMeta(rawUrl, options = {}) {
  let finalUrl = rawUrl;
  if (
    !options.skipDispatch &&
    state.ttnetReady &&
    electron.ttnet &&
    typeof electron.ttnet.urlDispatch === 'function'
  ) {
    try {
      const d = await electron.ttnet.urlDispatch(rawUrl);
      if (d && d.finalURL) finalUrl = d.finalURL;
    } catch (err) {
      debugBridgeCatch('ttFetchWithMeta.urlDispatch', err);
    }
  }

  const pkgVersion = getInstalledStudioVersion();
  const webcastSdkVersion = String(Number(pkgVersion.split('.').join('')) || 1412);
  const lang = 'en';
  const tz =
    (Intl &&
      Intl.DateTimeFormat &&
      Intl.DateTimeFormat().resolvedOptions &&
      Intl.DateTimeFormat().resolvedOptions().timeZone) ||
    'UTC';
  const { width: scrW, height: scrH } = getPrimaryScreenSize();
  const locale = (typeof app.getLocale === 'function' && app.getLocale()) || 'en-US';
  const defaultUa = session.defaultSession.getUserAgent() || '';
  const browserVersion = defaultUa.replace(/^Mozilla\//, '');

  const u = new URL(finalUrl);
  const commonParams = {
    aid: String(TIKTOK_STUDIO_AID),
    app_name: 'tiktok_live_studio',
    channel: 'studio',
    device_platform: 'windows',
    version_code: pkgVersion,
    version_name: pkgVersion,
    webcast_sdk_version: webcastSdkVersion,
    live_mode: '6',
    language: lang,
    app_language: lang,
    webcast_language: lang,
    device_id: state.deviceId,
    install_id: state.installId,
    timezone_name: tz,
    screen_width: String(scrW),
    screen_height: String(scrH),
    browser_language: locale,
    browser_platform: 'Win32',
    browser_name: 'Mozilla',
    browser_version: browserVersion,
  };
  if (state.userRegion) {
    commonParams.priority_region = state.userRegion;
  }

  for (const [k, v] of Object.entries(commonParams)) {
    if (v !== undefined && v !== null && String(v).length > 0 && !u.searchParams.has(k)) {
      u.searchParams.set(k, String(v));
    }
  }

  const method = String(options.method || 'GET').toUpperCase();
  const bodyStr =
    Buffer.isBuffer(options.body) ? options.body :
    options.body !== undefined && options.body !== null ? String(options.body) : undefined;

  const headers = {
    sdk_aid: String(TIKTOK_STUDIO_AID),
    'webcast-ntp-t0': String(performance.now()),
    ...(state.userRegion ? { 'x-tt-store-region': state.userRegion } : {}),
    ...(options.headers || {}),
  };

  if (['POST', 'PUT', 'PATCH'].includes(method) && bodyStr !== undefined) {
    const md5Hex = crypto
      .createHash('md5')
      .update(Buffer.isBuffer(bodyStr) ? bodyStr : Buffer.from(bodyStr, 'utf8'))
      .digest('hex');
    if (!headers['x-ss-stub']) {
      headers['x-ss-stub'] = md5Hex;
    }
  }

  let text = '';
  let bodyBuffer = Buffer.alloc(0);
  let setCookies = [];
  let status = 200;
  let respHeaders = {};

  if (electron.net && typeof electron.net.request === 'function') {
    const netRes = await sendElectronNetRequest(
      u.toString(),
      method,
      headers,
      bodyStr,
      options.timeoutMs || 45000,
      options.rejectRedirect
    );
    text = netRes.text;
    bodyBuffer = netRes.bodyBuffer || Buffer.from(text, 'utf8');
    setCookies = netRes.setCookies;
    status = netRes.status;
    respHeaders = netRes.headers;
  } else {
    const resp = await session.defaultSession.fetch(u.toString(), {
      method,
      headers,
      body: bodyStr,
      redirect: options.rejectRedirect ? 'error' : 'follow',
      credentials: 'include',
    });
    if (resp.headers && typeof resp.headers.getSetCookie === 'function') {
      setCookies = resp.headers.getSetCookie();
    } else if (resp.headers && resp.headers.get('set-cookie')) {
      setCookies = [resp.headers.get('set-cookie')];
    }
    const ab = await resp.arrayBuffer();
    bodyBuffer = Buffer.from(ab);
    text = bodyBuffer.toString('utf8').replace(/^\uFEFF/, '');
    status = resp.status;
    respHeaders = resp.headers;
  }

  let json = null;
  if (!options.binary) {
    try {
      json = JSON.parse(text);
    } catch {
      json = { rawText: text, httpStatus: status };
    }
  }
  return { json, bodyBuffer, setCookies, status, headers: respHeaders };
}

async function ttFetchJson(rawUrl, options = {}) {
  const { json } = await ttFetchWithMeta(rawUrl, options);
  return json;
}

async function ttFetchBinary(rawUrl, options = {}) {
  const { bodyBuffer, status, headers } = await ttFetchWithMeta(rawUrl, {
    ...options,
    binary: true,
  });
  return { bodyBuffer, status, headers };
}

// Fetch signed CDN image URLs verbatim via pure Node HTTPS (completely bypassing TTNet /
// Chromium hooks so CDN x-signature HMAC query parameters are never mutated or intercepted).
function fetchRawHttpsBinary(rawUrl, timeoutMs = 4500, redirectsLeft = 4) {
  const rawUa = (session && session.defaultSession && session.defaultSession.getUserAgent()) || '';
  const defaultUa =
    (typeof sanitizeBrowserUserAgent === 'function' ? sanitizeBrowserUserAgent(rawUa) : rawUa) ||
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36';
  const headers = {
    'User-Agent': defaultUa,
    Accept: 'image/png,image/jpeg,image/webp,*/*;q=0.8',
    Referer: 'https://www.tiktok.com/',
  };

  return new Promise((resolve, reject) => {
    let parsed;
    try {
      parsed = new URL(rawUrl);
    } catch (err) {
      reject(err);
      return;
    }
    const mod = parsed.protocol === 'http:' ? http : https;
    const req = mod.request(
      parsed,
      {
        method: 'GET',
        headers,
      },
      (resp) => {
        const status = Number(resp.statusCode) || 0;
        const loc = resp.headers && resp.headers.location;
        if (
          (status === 301 || status === 302 || status === 303 || status === 307 || status === 308) &&
          loc &&
          redirectsLeft > 0
        ) {
          resp.resume();
          clearTimeout(timer);
          let nextUrl = '';
          try {
            nextUrl = new URL(String(loc), parsed).toString();
          } catch {
            reject(new Error('invalid redirect url'));
            return;
          }
          if (!/^https:\/\//i.test(nextUrl)) {
            reject(new Error('non-https redirect blocked'));
            return;
          }
          fetchRawHttpsBinary(nextUrl, timeoutMs, redirectsLeft - 1).then(resolve, reject);
          return;
        }

        const chunks = [];
        let totalLen = 0;
        resp.on('data', (chunk) => {
          const b = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
          totalLen += b.length;
          if (totalLen <= 2 * 1024 * 1024) {
            chunks.push(b);
          } else {
            resp.destroy();
          }
        });
        resp.on('error', (err) => {
          clearTimeout(timer);
          reject(err);
        });
        resp.on('end', () => {
          clearTimeout(timer);
          resolve({
            bodyBuffer: totalLen <= 2 * 1024 * 1024 ? Buffer.concat(chunks) : Buffer.alloc(0),
            status,
          });
        });
      }
    );

    const timer = setTimeout(() => {
      try {
        req.destroy(new Error(`HTTPS CDN request timed out after ${timeoutMs}ms`));
      } catch {
        // Best-effort socket teardown after request timeout.
      }
    }, timeoutMs);

    req.on('error', (err) => {
      clearTimeout(timer);
      reject(err);
    });
    req.end();
  });
}

// Electron net fallback for environments behind an OS proxy or cookie-gated TikTok CDN edges.
function fetchRawCdnBinary(rawUrl, timeoutMs = 4500) {
  const rawUa = (session && session.defaultSession && session.defaultSession.getUserAgent()) || '';
  const defaultUa =
    (typeof sanitizeBrowserUserAgent === 'function' ? sanitizeBrowserUserAgent(rawUa) : rawUa) ||
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36';
  const headers = {
    'User-Agent': defaultUa,
    Accept: 'image/png,image/jpeg,image/webp,*/*;q=0.8',
    Referer: 'https://www.tiktok.com/',
  };

  if (electron.net && typeof electron.net.request === 'function') {
    return new Promise((resolve, reject) => {
      const reqOpts = {
        url: rawUrl,
        method: 'GET',
        redirect: 'follow',
      };
      if (session && session.defaultSession) {
        reqOpts.session = session.defaultSession;
        reqOpts.credentials = 'include';
      }
      const req = electron.net.request(reqOpts);
      for (const [k, v] of Object.entries(headers)) {
        if (v) req.setHeader(k, String(v));
      }
      let settled = false;
      const timer = setTimeout(() => {
        if (!settled) {
          settled = true;
          try {
            req.abort();
          } catch {
            // Best-effort abort on timed-out CDN binary request.
          }
          reject(new Error(`CDN request timed out after ${timeoutMs}ms`));
        }
      }, timeoutMs);

      req.on('response', (resp) => {
        const chunks = [];
        let totalLen = 0;
        resp.on('data', (chunk) => {
          const b = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
          totalLen += b.length;
          if (totalLen <= 2 * 1024 * 1024) {
            chunks.push(b);
          }
        });
        resp.on('error', (err) => {
          if (!settled) {
            settled = true;
            clearTimeout(timer);
            reject(err);
          }
        });
        resp.on('end', () => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          resolve({
            bodyBuffer: totalLen <= 2 * 1024 * 1024 ? Buffer.concat(chunks) : Buffer.alloc(0),
            status: resp.statusCode || 200,
          });
        });
      });

      req.on('error', (err) => {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          reject(err);
        }
      });

      req.end();
    });
  }

  return (async () => {
    const controller = typeof AbortController === 'function' ? new AbortController() : null;
    const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;
    try {
      const resp = await globalThis.fetch(rawUrl, {
        method: 'GET',
        headers,
        redirect: 'follow',
        signal: controller ? controller.signal : undefined,
      });
      const ab = await resp.arrayBuffer();
      return {
        bodyBuffer: Buffer.from(ab),
        status: resp.status || 200,
      };
    } finally {
      if (timer) clearTimeout(timer);
    }
  })();
}

// Lightweight RFC 6455 WebSocket client over node:tls / node:net so the headless bridge
// can carry authenticated Electron session cookies without spawning a BrowserWindow.

function generateClientSecret(len = 8) {
  const alphabet = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ';
  const max = Math.floor(256 / alphabet.length) * alphabet.length;
  let out = '';
  while (out.length < len) {
    const bytes = crypto.randomBytes(len * 2);
    for (const b of bytes) {
      // Rejection sampling avoids the modulo bias of `bytes[i] % alphabet.length`
      // so every character of the QR-login client secret is uniformly distributed.
      if (b < max) out += alphabet[b % alphabet.length];
      if (out.length === len) break;
    }
  }
  return out;
}

function injectClientSecretIntoQrUrl(indexUrl, clientSecret) {
  if (!indexUrl || typeof indexUrl !== 'string') return '';
  try {
    const outer = new URL(indexUrl, 'https://www.tiktok.com');
    const nextRaw = outer.searchParams.get('next_url');
    if (nextRaw) {
      const nextParsed = new URL(nextRaw, 'https://www.tiktok.com');
      nextParsed.searchParams.set('client_secret', clientSecret);
      outer.searchParams.set('next_url', nextParsed.toString());
    }
    return outer.toString();
  } catch {
    return indexUrl;
  }
}

function qrStatusPriority(status) {
  switch (status) {
    case 'confirmed':
      return 5;
    case 'scanned':
      return 4;
    case 'expired':
    case 'refuse':
    case 'error':
      return 3;
    case 'new':
      return 2;
    default:
      return 0;
  }
}

async function buildAuthStatus() {
  const cookies = await session.defaultSession.cookies.get({});
  const names = new Set(cookies.map((c) => c.name));
  const hasSession =
    names.has('sessionid') || names.has('sessionid_ss') || names.has('sid_tt');
  const uidCookie = cookies.find((c) => c.name === 'uid_tt' || c.name === 'uid_tt_ss');
  if (!hasSession) {
    return { loggedIn: false, uid: '', nickname: '', cookieCount: cookies.length };
  }

  const countryCookie = cookies.find((c) => c.name === 'store-country-code');
  if (countryCookie && countryCookie.value) {
    state.userRegion = String(countryCookie.value).trim().toUpperCase();
  }
  const idcCookie = cookies.find((c) => c.name === 'store-idc' || c.name === 'tt-target-idc');
  if (idcCookie && idcCookie.value) {
    const idc = idcCookie.value.toLowerCase();
    if (idc.includes('useast') || idc.includes('maliva') || idc.includes('us')) {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-c-useast1a.tiktokv.com';
    } else if (idc.includes('eu') || idc.includes('no1a') || idc.includes('ie')) {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-no1a.tiktokv.eu';
    } else {
      state.regionalWebcastBaseUrl = 'https://webcast16-normal-c-alisg.tiktokv.com';
    }
  }

  let nickname = '';
  let uid = uidCookie ? uidCookie.value : '';
  let avatarUrl = '';
  // Room live akun login (kalau sedang live): overlay auto-nyambung
  // ke room ini tanpa setting manual. Field dicari defensif karena
  // bentuk live_info bisa beda antar region/versi.
  let liveRoomId = '';
  const pickLiveRoomId = (data) => {
    if (!data || typeof data !== 'object') return '';
    const candidates = [
      data.room_id, data.roomId, data.live_room_id, data.liveRoomId,
      data.room && (data.room.id_str || data.room.id),
      data.user && (data.user.room_id || data.user.roomId),
      data.anchor && (data.anchor.room_id || data.anchor.roomId),
    ];
    for (const c of candidates) {
      const s = String(c == null ? '' : c).trim();
      if (s && s !== '0') return s;
    }
    return '';
  };

  const webcastCandidates = [
    'https://webcast.tiktokv.com',
    state.regionalWebcastBaseUrl,
    'https://webcast16-normal-c-alisg.tiktokv.com',
    'https://webcast16-normal-c-useast1a.tiktokv.com',
  ];
  for (const base of new Set(webcastCandidates)) {
    try {
      const info = await ttFetchJson(`${base}/webcast/anchor/live_info/get/`);
      if (info && info.data && info.data.user) {
        state.webcastBaseUrl = base;
        if (!liveRoomId) liveRoomId = pickLiveRoomId(info.data);
        uid = info.data.user.id_str || uid;
        nickname = info.data.user.nickname || info.data.user.display_id || '';
        const thumb = selectPreferredImageUrl(
          info.data.user.avatar_thumb,
          info.data.user.avatar_medium,
          info.data.user.avatar_large
        );
        if (thumb && /^https:\/\//i.test(String(thumb))) {
          avatarUrl = String(thumb);
        }
        if (nickname || uid) break;
      }
    } catch (err) {
      debugBridgeCatch('buildAuthStatus.webcastInfo', err);
    }
  }

  if (!nickname || !avatarUrl) {
    try {
      const acc = await ttFetchJson('https://www.tiktok.com/passport/web/account/info/');
      if (acc && acc.data) {
        uid = String(acc.data.user_id_str || acc.data.user_id || uid);
        if (!nickname) {
          nickname = acc.data.username || acc.data.screen_name || '';
        }
        if (!avatarUrl && acc.data.avatar_url && /^https:\/\//i.test(String(acc.data.avatar_url))) {
          avatarUrl = String(acc.data.avatar_url);
        }
      }
    } catch (err) {
      debugBridgeCatch('buildAuthStatus.accountInfo', err);
    }
  }

  return { loggedIn: true, uid, nickname, avatarUrl, liveRoomId, cookieCount: cookies.length };
}


  return {
    loadOrCreateDeviceIds,
    installPassportWebRequestHooks,
    parseSetCookieLine,
    syncSessionCookiesAcrossDomains,
    refreshMetaSecDomain,
    getInstalledStudioVersion,
    initTtnetBeforeReady,
    initTtnetAndMetaSec,
    getPrimaryScreenSize,
    sendElectronNetRequest,
    ttFetchWithMeta,
    ttFetchJson,
    ttFetchBinary,
    fetchRawHttpsBinary,
    fetchRawCdnBinary,
    generateClientSecret,
    injectClientSecretIntoQrUrl,
    qrStatusPriority,
    buildAuthStatus,
  };
};
