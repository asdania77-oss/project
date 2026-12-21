'use strict';

/**
 * Extracts embedded protobufjs JSON descriptors (ls_base, ls_config, ls_game,
 * ls_monitor, ls_window, ls_audio, ls_canvas, ls_layout, ls_rtmp,
 * ls_videoqualitymanager, ttlh_proto, etc.) from a locally installed
 * TikTok LIVE Studio main-bundle.js into bridge/proto/mediasdk_proto.json.
 *
 * Strictly read-only against the TikTok LIVE Studio installation directory.
 * Compatible with both standard Node.js and ELECTRON_RUN_AS_NODE=1.
 */

const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
function loadProtobufjs(outPathHint) {
  const candidates = [
    // Installed payload layout: <root>/scripts + <root>/bridge/app/node_modules
    path.join(__dirname, '../bridge/app'),
    path.join(__dirname, '../bridge'),
    __dirname,
    process.cwd(),
    path.join(process.cwd(), 'bridge/app'),
  ];
  if (outPathHint) {
    // Engine staging layout: <runtime>/resources/app/proto/mediasdk_proto.json
    // with the bridge copied to <runtime>/resources/app (node_modules beside it).
    candidates.push(path.resolve(path.dirname(outPathHint), '..'));
    candidates.push(path.resolve(path.dirname(outPathHint), '../..'));
  }
  if (process.env.NODE_PATH) {
    for (const entry of process.env.NODE_PATH.split(path.delimiter)) {
      if (entry.trim()) candidates.push(entry.trim());
    }
  }
  const tried = [];
  for (const base of candidates) {
    try {
      return require(require.resolve('protobufjs', { paths: [base] }));
    } catch {
      tried.push(base);
    }
    try {
      return require(path.join(base, 'node_modules', 'protobufjs'));
    } catch {}
  }
  throw new Error(
    'protobufjs module not found (incomplete TikTok Rust Lite package; ' +
      'run the Setup installer instead of the bare exe). Searched: ' +
      tried.join('; ')
  );
}

function parseSemverTuple(raw) {
  const m = /^v?(\d+)\.(\d+)\.(\d+)/i.exec(String(raw || '').trim());
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
}

function compareSemver(a, b) {
  for (let i = 0; i < 3; i++) {
    const av = a ? a[i] : 0;
    const bv = b ? b[i] : 0;
    if (av !== bv) return av - bv;
  }
  return 0;
}

function resolveVersionDirInBase(baseDir) {
  if (!baseDir) return null;
  const directBundle = path.join(baseDir, 'resources', 'app', 'electron', 'main-bundle.js');
  if (fs.existsSync(directBundle)) return baseDir;
  if (!fs.existsSync(baseDir)) return null;

  const launcherCfg = path.join(baseDir, 'launcher_config.json');
  if (fs.existsSync(launcherCfg)) {
    try {
      const cfg = JSON.parse(fs.readFileSync(launcherCfg, 'utf8').replace(/^\uFEFF/, ''));
      if (cfg && cfg.cur_path) {
        const cand = path.join(baseDir, String(cfg.cur_path).trim());
        if (fs.existsSync(path.join(cand, 'resources', 'app', 'electron', 'main-bundle.js'))) {
          return cand;
        }
      }
    } catch {}
  }

  let bestDir = null;
  let bestVer = null;
  try {
    for (const ent of fs.readdirSync(baseDir, { withFileTypes: true })) {
      if (!ent.isDirectory()) continue;
      const cand = path.join(baseDir, ent.name);
      if (!fs.existsSync(path.join(cand, 'resources', 'app', 'electron', 'main-bundle.js'))) {
        continue;
      }
      let ver = null;
      const pkg = path.join(cand, 'resources', 'app', 'package.json');
      if (fs.existsSync(pkg)) {
        try {
          const pj = JSON.parse(fs.readFileSync(pkg, 'utf8').replace(/^\uFEFF/, ''));
          ver = parseSemverTuple(pj.version);
        } catch {}
      }
      if (!ver) ver = parseSemverTuple(ent.name);
      if (!bestDir || compareSemver(ver, bestVer) > 0) {
        bestDir = cand;
        bestVer = ver;
      }
    }
  } catch {}
  return bestDir;
}

function resolveDefaultMainBundle() {
  const roots = [];
  if (process.env.TTL_SOURCE_DIR && process.env.TTL_SOURCE_DIR.trim()) {
    roots.push(process.env.TTL_SOURCE_DIR.trim());
  }
  roots.push(
    'C:\\Program Files\\TikTok LIVE Studio',
    'C:\\Program Files (x86)\\TikTok LIVE Studio'
  );
  if (process.env.LOCALAPPDATA) {
    roots.push(
      path.join(process.env.LOCALAPPDATA, 'Programs', 'TikTok LIVE Studio'),
      path.join(process.env.LOCALAPPDATA, 'TikTok LIVE Studio')
    );
  }
  for (const r of roots) {
    const dir = resolveVersionDirInBase(r);
    if (dir) {
      return path.join(dir, 'resources', 'app', 'electron', 'main-bundle.js');
    }
  }
  return 'C:\\Program Files\\TikTok LIVE Studio\\1.41.2\\resources\\app\\electron\\main-bundle.js';
}

function extractBalancedObject(src, openBraceIdx) {
  let depth = 0;
  let inStr = null;
  let escape = false;
  for (let idx = openBraceIdx; idx < src.length; idx++) {
    const ch = src[idx];
    if (inStr) {
      if (escape) {
        escape = false;
      } else if (ch === '\\') {
        escape = true;
      } else if (ch === inStr) {
        inStr = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'" || ch === '`') {
      inStr = ch;
    } else if (ch === '{') {
      depth += 1;
    } else if (ch === '}') {
      depth -= 1;
      if (depth === 0) {
        return src.slice(openBraceIdx, idx + 1);
      }
    }
  }
  throw new Error(`Unbalanced object literal starting at offset ${openBraceIdx}`);
}

function extractMediasdkProto(bundlePath = null, outPath = null) {
  const resolvedBundle = bundlePath || resolveDefaultMainBundle();
  const targetOut =
    outPath || path.resolve(__dirname, '..', 'bridge', 'proto', 'mediasdk_proto.json');
  if (!fs.existsSync(resolvedBundle)) {
    throw new Error(`TikTok LIVE Studio main-bundle.js not found at: ${resolvedBundle}`);
  }

  const text = fs.readFileSync(resolvedBundle, 'utf8');
  const addRegex = /\.addJSON\(\s*([\w$]+)\s*\)/g;
  const jsObjects = [];
  let match;

  while ((match = addRegex.exec(text)) !== null) {
    const varName = match[1];
    const windowStart = Math.max(0, match.index - 200000);
    const windowSlice = text.slice(windowStart, match.index);
    const escapedVar = varName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    // '$' is a valid leading character in a minified identifier, but not a regex word character.
    const assignRegex = new RegExp(`(?<![\\w$])${escapedVar}\\s*=\\s*\\{`, 'g');
    let lastAssign = null;
    let assignMatch;
    while ((assignMatch = assignRegex.exec(windowSlice)) !== null) {
      lastAssign = assignMatch;
    }
    if (!lastAssign) continue;
    const bracePos = windowStart + lastAssign.index + lastAssign[0].length - 1;
    const literal = extractBalancedObject(text, bracePos);
    if (literal.includes('"nested"') || literal.includes('nested:')) {
      jsObjects.push(literal);
    }
  }

  if (jsObjects.length === 0) {
    throw new Error('No protobufjs JSON descriptors found in main-bundle.js');
  }

  const merged = { nested: {} };
  for (const lit of jsObjects) {
    const obj = vm.runInNewContext('(' + lit + ')', Object.create(null), { timeout: 1000 });
    for (const [k, v] of Object.entries(obj)) {
      if (!merged.nested[k]) {
        merged.nested[k] = v;
      } else if (v && v.nested && merged.nested[k].nested) {
        Object.assign(merged.nested[k].nested, v.nested);
      }
    }
  }

  // Resolve cross-namespace references before publishing a schema or swapping the engine.
  const protobuf = loadProtobufjs(targetOut);
  const root = protobuf.Root.fromJSON(merged);
  root.resolveAll();
  for (const name of ['ls_source.SourceInfo', 'ls_browser.CreateParam', 'ls_monitor.EnumMonitors.Request']) {
    root.lookupType(name);
  }

  const rawJson = JSON.stringify(merged, null, 2);
  fs.mkdirSync(path.dirname(targetOut), { recursive: true });
  // Test workers can extract the same schema concurrently. Publish only complete files.
  const temp = targetOut + '.' + require('node:crypto').randomUUID() + '.tmp';
  try {
    fs.writeFileSync(temp, rawJson, { encoding: 'utf8', flag: 'wx' });
    fs.renameSync(temp, targetOut);
  } finally {
    fs.rmSync(temp, { force: true });
  }
  return {
    outPath: targetOut,
    bytes: Buffer.byteLength(rawJson, 'utf8'),
    namespaces: Object.keys(merged.nested).sort(),
  };
}

if (require.main === module) {
  const bundleArg = process.argv[2] || resolveDefaultMainBundle();
  const outArg = process.argv[3] || null;
  const info = extractMediasdkProto(bundleArg, outArg);
  process.stdout.write(
    `Extracted ${info.namespaces.length} MediaSDK Protobuf namespaces -> ${info.outPath} (${info.bytes} bytes)\n`
  );
}

module.exports = { extractMediasdkProto, resolveDefaultMainBundle };
