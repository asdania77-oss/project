'use strict';
/* DWDA Overlay Pack — alert gift/follow/share, top gifter, target gift,
 * tulisan berjalan, chat overlay. Satu plugin, banyak pilihan:
 *   ?show=alert,topgifter,top3,goal,ticker,chat,activity,branding (default: semua nyala;
 *     branding = roda teks berputar, tengah menyala besar;
 *     top3 = podium 3 pemberi hadiah bermahkota + avatar asli;
 *     activity = daftar aktivitas bergulir di samping: komen, gift,
 *     follow, share, repost, bergabung, tap-tap, subscribe)
 *   ?goal=1000&goalLabel=Target+Gift         (target dalam diamond)
 *   ?ticker=Teks+pengumuman&tickerSpeed=1.5  (tulisan berjalan + kecepatan 0.25-3x, dari Properties)
 *   ?brand=TEKS1|TEKS2|...                  (isi roda branding, 4-10 baris)
 *   ?theme=blue|purple|pink|green|orange|red|gold|cyan (warna tema)
 *   ?bg=transparent|dark|blue|purple|glass|accent (background)
 *   ?font=modern|impact|rounded|mono|serif|condensed
 *   ?test=1                                  (demo simulasi otomatis)
 *   ?dur=5&enter=left&exit=fade&idle=float   (animasi dari Properties:
 *     dur = detik tampil, 0/kosong = selalu tampil / bawaan alert;
 *     enter = pop|bottom|top|left|right|fade|zoom;
 *     exit  = shrink|bottom|top|left|right|fade|zoom;
 *     idle  = glow|float|shine|none, efek selama tetap tampil)
 * Event live masuk lewat SSE same-origin "events" (push, tanpa polling).
 * Event simulasi selalu berlabel SIMULASI di layar.
 */
(function () {
  var params = new URLSearchParams(location.search);
  var showParam = params.get('show');
  var show = showParam
    ? showParam.split(',').map(function (s) { return s.trim().toLowerCase(); })
    : ['alert', 'topgifter', 'goal', 'ticker', 'chat']; // top3 dipilih khusus (?show=top3 / Sources > Top 3)
  function enabled(name) { return show.indexOf(name) !== -1; }
  /* Satu overlay saja (?show=top3 dsb): mode solo — isi mengisi penuh
   * layer-nya dan skala mengikuti resize, bukan nempel kecil di pojok
   * viewport full-canvas. */
  if (show.length === 1) {
    document.body.classList.add('solo');
    document.body.dataset.show = show[0];
  }
  ['alert', 'topgifter', 'top3', 'goal', 'ticker', 'chat', 'activity', 'branding'].forEach(function (name) {
    if (!enabled(name)) {
      var el = document.getElementById(name);
      if (el) el.classList.add('hidden');
    }
  });

  var reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  /* ---- tema warna aksen per overlay (Properties / kartu Theme) ---- */
  var THEMES = ['blue', 'purple', 'pink', 'green', 'orange', 'red', 'gold', 'cyan'];
  var theme = (params.get('theme') || 'pink').toLowerCase();
  if (THEMES.indexOf(theme) === -1) theme = 'pink';
  document.body.dataset.theme = theme;
  var BGS = ['transparent', 'dark', 'blue', 'purple', 'glass', 'accent'];
  var bg = (params.get('bg') || 'default').toLowerCase();
  if (bg !== 'default' && BGS.indexOf(bg) === -1) bg = 'default';
  document.body.dataset.bg = bg;
  var FONTS = ['modern', 'impact', 'rounded', 'mono', 'serif', 'condensed'];
  var font = (params.get('font') || 'modern').toLowerCase();
  if (FONTS.indexOf(font) === -1) font = 'modern';
  document.body.dataset.font = font;

  /* ---- pengaturan animasi dari Properties aplikasi ---- */
  function pickParam(name, allowed, fallback) {
    var v = (params.get(name) || '').toLowerCase();
    return allowed.indexOf(v) !== -1 ? v : fallback;
  }
  var anim = {
    dur: Math.min(120, Math.max(0, parseFloat(params.get('dur')) || 0)),
    enter: pickParam('enter', ['pop', 'bottom', 'top', 'left', 'right', 'fade', 'zoom'], 'pop'),
    exit: pickParam('exit', ['shrink', 'bottom', 'top', 'left', 'right', 'fade', 'zoom'], 'shrink'),
    idle: pickParam('idle', ['glow', 'float', 'shine', 'none'], 'glow'),
  };
  var ENTER_MS = 550;
  var EXIT_MS = 420;
  function applyEnter(el) {
    if (!el || reducedMotion) return;
    el.classList.remove('exit-' + anim.exit);
    void el.offsetWidth; // restart animasi masuk
    el.classList.add('enter-' + anim.enter);
    setTimeout(function () { el.classList.remove('enter-' + anim.enter); }, ENTER_MS);
  }
  function applyIdle(el) {
    if (!el || anim.idle === 'none' || reducedMotion) return;
    el.classList.add('idle-' + anim.idle);
  }
  function applyExit(el, done) {
    if (!el || reducedMotion) { if (done) done(); return; }
    el.classList.remove('idle-' + anim.idle, 'enter-' + anim.enter);
    void el.offsetWidth;
    el.classList.add('exit-' + anim.exit);
    setTimeout(function () {
      el.classList.remove('exit-' + anim.exit);
      if (done) done();
    }, EXIT_MS);
  }
  /* Overlay persisten: masuk sekali, efek idle terus. Klo dur > 0,
   * keluar sendiri sesudah dur detik dan muncul lagi saat event
   * terkait datang (showPersistent). */
  var persistentTimers = {};
  function showPersistent(name) {
    if (!enabled(name)) return;
    var el = document.getElementById(name);
    if (!el) return;
    var wasHidden = el.classList.contains('hidden');
    el.classList.remove('hidden');
    if (wasHidden) applyEnter(el);
    applyIdle(el);
    if (anim.dur > 0) {
      clearTimeout(persistentTimers[name]);
      persistentTimers[name] = setTimeout(function () {
        applyExit(el, function () { el.classList.add('hidden'); });
      }, anim.dur * 1000);
    }
    // Roda Aktivitas Live: nyalakan lagi putarannya tiap overlay
    // ditampilkan (mis. sesudah sembunyi karena durasi habis).
    if (name === 'activity' && actReady) startActivitySpin();
    if (name === 'branding' && typeof startBrandingSpin === 'function') startBrandingSpin();
  }
  var actReady = false; // true sesudah bagian Aktivitas Live siap
  ['topgifter', 'top3', 'goal', 'chat', 'ticker', 'activity', 'branding'].forEach(function (name) {
    if (!enabled(name)) return;
    var el = document.getElementById(name);
    if (el) el.classList.remove('hidden');
    applyEnter(el);
    applyIdle(el);
    if (anim.dur > 0) showPersistent(name);
  });

  /* ---------------- ticker ---------------- */
  var tickerText =
    params.get('ticker') ||
    'Selamat datang di live! Tap-tap layar, follow, dan kirim gift untuk mendukung host 💖';
  // Dua salinan identik supaya loop marquee CSS (-50%) mulus tanpa lompat.
  var tickerTrack = document.getElementById('ticker-track');
  // Kecepatan dari Properties: 1x = 22 detik per putaran (CSS bawaan).
  var tickerSpeed = Math.min(3, Math.max(0.25, parseFloat(params.get('tickerSpeed')) || 1));
  tickerTrack.style.animationDuration = 22 / tickerSpeed + 's';
  for (var t = 0; t < 2; t++) {
    var half = document.createElement('span');
    half.className = 'ticker-half';
    half.textContent = tickerText + '   •   ';
    tickerTrack.appendChild(half);
  }

  /* ---------------- goal ---------------- */
  var goalTarget = Math.max(1, parseInt(params.get('goal'), 10) || 1000);
  var goalLabel = params.get('goalLabel') || 'Target Gift';
  var goalTotal = 0;
  var goalShown = 0; // angka yang sedang tampil (untuk count-up)
  var goalRaf = null;
  document.getElementById('goal-label').textContent = '🎯 ' + goalLabel;
  function renderGoalText(value) {
    var pct = Math.min(100, Math.round((value / goalTarget) * 100));
    document.getElementById('goal-text').textContent =
      value + ' / ' + goalTarget + ' 💎 (' + pct + '%)';
  }
  function renderGoal() {
    // Bar: scaleX (transform) ditransisikan CSS, bukan width — ringan di CPU.
    var ratio = Math.min(1, goalTotal / goalTarget);
    document.getElementById('goal-fill').style.transform = 'scaleX(' + ratio + ')';
    if (goalRaf) cancelAnimationFrame(goalRaf);
    if (reducedMotion || goalShown === goalTotal) {
      goalShown = goalTotal;
      renderGoalText(goalShown);
      return;
    }
    // Count-up ringan ±600ms, satu rAF, berhenti sendiri.
    var from = goalShown;
    var to = goalTotal;
    var start = null;
    var step = function (now) {
      if (start === null) start = now;
      var p = Math.min(1, (now - start) / 600);
      var eased = 1 - Math.pow(1 - p, 3);
      goalShown = Math.round(from + (to - from) * eased);
      renderGoalText(goalShown);
      goalRaf = p < 1 ? requestAnimationFrame(step) : null;
    };
    goalRaf = requestAnimationFrame(step);
  }
  renderGoal();

  /* ---------------- top gifter ---------------- */
  var gifters = new Map(); // user_id/name -> {name, diamonds, avatar, avatarFallbacks}
  function renderTopGifter(changedKey) {
    var list = document.getElementById('topgifter-list');
    var rows = [...gifters.entries()]
      .map(function (entry) {
        return { key: String(entry[0]), name: entry[1].name, diamonds: entry[1].diamonds };
      })
      .sort(function (a, b) { return b.diamonds - a.diamonds; })
      .slice(0, 5);
    if (!rows.length) {
      list.textContent = '';
      var empty = document.createElement('li');
      empty.className = 'empty';
      empty.textContent = 'Belum ada gift';
      list.appendChild(empty);
      return;
    }
    // FLIP: catat posisi lama tiap baris, susun ulang, lalu geser balik
    // pakai transform dan biarkan transisi CSS menganimasikan ke posisi baru.
    var existing = new Map();
    var oldTop = new Map();
    [...list.children].forEach(function (li) {
      if (li.dataset.key !== undefined) {
        existing.set(li.dataset.key, li);
        oldTop.set(li.dataset.key, li.getBoundingClientRect().top);
      }
    });
    var keep = new Set(rows.map(function (r) { return r.key; }));
    existing.forEach(function (li, key) { if (!keep.has(key)) li.remove(); });
    [...list.children].forEach(function (li) {
      if (li.dataset.key === undefined) li.remove(); // baris "Belum ada gift"
    });
    rows.forEach(function (row) {
      var li = existing.get(row.key);
      var isNew = !li;
      if (isNew) {
        li = document.createElement('li');
        li.dataset.key = row.key;
        li.className = 'row-in'; // baris baru masuk bergeser dari kanan
      }
      li.classList.toggle('bump', row.key === String(changedKey));
      li.textContent = '';
      li.appendChild(document.createTextNode(row.name + ' '));
      var d = document.createElement('span');
      d.className = 'diamonds';
      d.textContent = row.diamonds + ' 💎';
      li.appendChild(d);
      list.appendChild(li); // memindahkan baris lama ke urutan peringkat baru
    });
    if (reducedMotion) return;
    rows.forEach(function (row) {
      var li = existing.get(row.key);
      if (!li || !oldTop.has(row.key)) return;
      var delta = oldTop.get(row.key) - li.getBoundingClientRect().top;
      if (!delta) return;
      li.style.transition = 'none';
      li.style.transform = 'translateY(' + delta + 'px)';
      void li.offsetWidth; // paksa reflow supaya transisi jalan dari posisi lama
      li.style.transition = '';
      li.style.transform = '';
    });
  }


  /* ---------------- top 3 pemberi hadiah (podium bermahkota) ---------------- */
  // Mahkota emas gambar sendiri (SVG), bukan aset/logo resmi mana pun.
  var CROWN_SVG =
    '<svg viewBox="0 0 100 64" aria-hidden="true">' +
    '<path d="M6 54 L14 18 L34 38 L50 8 L66 38 L86 18 L94 54 Z" ' +
    'fill="#ffd700" stroke="#b8860b" stroke-width="3" stroke-linejoin="round"/>' +
    '<rect x="6" y="52" width="88" height="9" rx="4" fill="#f6c90e" stroke="#b8860b" stroke-width="3"/>' +
    '<circle cx="14" cy="14" r="6" fill="#ffe873" stroke="#b8860b" stroke-width="2.5"/>' +
    '<circle cx="50" cy="6" r="7" fill="#ffe873" stroke="#b8860b" stroke-width="2.5"/>' +
    '<circle cx="86" cy="14" r="6" fill="#ffe873" stroke="#b8860b" stroke-width="2.5"/>' +
    '<circle cx="32" cy="46" r="4.5" fill="#ff2ea6"/>' +
    '<circle cx="50" cy="42" r="5.5" fill="#00e5ff"/>' +
    '<circle cx="68" cy="46" r="4.5" fill="#ff2ea6"/></svg>';
  var MEDALS = ['🥇', '🥈', '🥉'];
  function initials(name) {
    var parts = String(name || 'P').trim().split(/\s+/).filter(Boolean);
    var out = parts.slice(0, 2).map(function (w) { return w[0].toUpperCase(); }).join('');
    return out || 'P';
  }
  function avatarNode(row) {
    // Foto profil asli dari event gift; gagal dimuat -> inisial nama.
    var wrap = document.createElement('div');
    wrap.className = 'top3-avatar';
    var fallback = document.createElement('span');
    fallback.className = 'top3-initials';
    fallback.textContent = initials(row.name);
    wrap.appendChild(fallback);
    var urls = [row.avatar].concat(row.avatarFallbacks || [])
      .filter(function (u) { return typeof u === 'string' && /^https:\/\//.test(u); });
    if (urls.length) {
      var img = document.createElement('img');
      img.alt = '';
      img.referrerPolicy = 'no-referrer';
      var idx = 0;
      img.onerror = function () {
        idx += 1;
        if (idx < urls.length) img.src = urls[idx];
        else img.remove(); // inisial tetap tampil, tidak kosong/rusak
      };
      img.src = urls[0];
      wrap.appendChild(img);
    }
    return wrap;
  }
  function renderTop3(changedKey) {
    var podium = document.getElementById('top3-podium');
    if (!podium) return;
    var rows = [...gifters.entries()]
      .map(function (entry) {
        return { key: String(entry[0]), name: entry[1].name,
                 diamonds: entry[1].diamonds, avatar: entry[1].avatar,
                 avatarFallbacks: entry[1].avatarFallbacks };
      })
      .sort(function (a, b) { return b.diamonds - a.diamonds; })
      .slice(0, 3);
    // FLIP: posisi lama tiap kartu, susun ulang urutan podium
    // (2 - 1 - 3), lalu geser balik pakai transform.
    var existing = new Map();
    var oldPos = new Map();
    [...podium.children].forEach(function (card) {
      if (card.dataset.key !== undefined) {
        existing.set(card.dataset.key, card);
        var r = card.getBoundingClientRect();
        oldPos.set(card.dataset.key, { x: r.left, y: r.top });
      }
    });
    var keep = new Set(rows.map(function (r) { return r.key; }));
    existing.forEach(function (card, key) { if (!keep.has(key)) card.remove(); });
    [...podium.children].forEach(function (card) {
      if (card.dataset.key === undefined) card.remove(); // teks kosong
    });
    if (!rows.length) {
      var empty = document.createElement('div');
      empty.className = 'top3-empty';
      empty.textContent = '👑 Belum ada pemberi hadiah';
      podium.appendChild(empty);
      return;
    }
    var rankOf = new Map(rows.map(function (r, i) { return [r.key, i]; }));
    var order = [rows[1], rows[0], rows[2]].filter(Boolean); // 2 - 1 - 3
    order.forEach(function (row) {
      var rank = rankOf.get(row.key);
      var card = existing.get(row.key);
      var isNew = !card;
      if (isNew) {
        card = document.createElement('div');
        card.dataset.key = row.key;
        card.className = 'top3-card row-in';
      }
      card.classList.remove('rank-1', 'rank-2', 'rank-3');
      card.classList.add('rank-' + (rank + 1));
      card.classList.toggle('bump', row.key === String(changedKey));
      card.textContent = '';
      if (rank === 0) {
        var crown = document.createElement('div');
        crown.className = 'top3-crown';
        crown.innerHTML = CROWN_SVG;
        card.appendChild(crown);
      }
      card.appendChild(avatarNode(row));
      var medal = document.createElement('div');
      medal.className = 'top3-medal';
      medal.textContent = MEDALS[rank] + ' #' + (rank + 1);
      card.appendChild(medal);
      var name = document.createElement('div');
      name.className = 'top3-name';
      name.textContent = row.name;
      card.appendChild(name);
      var coins = document.createElement('div');
      coins.className = 'top3-coins';
      coins.textContent = row.diamonds + ' 💎';
      card.appendChild(coins);
      // Panggung podium: peringkat 1 paling tinggi di tengah,
      // peringkat 2 dan 3 lebih rendah di samping.
      var stage = document.createElement('div');
      stage.className = 'top3-stage stage-' + (rank + 1);
      stage.textContent = String(rank + 1);
      card.appendChild(stage);
      podium.appendChild(card);
    });
    if (reducedMotion) return;
    order.forEach(function (row) {
      var card = existing.get(row.key);
      if (!card || !oldPos.has(row.key)) return;
      var r = card.getBoundingClientRect();
      var dx = oldPos.get(row.key).x - r.left;
      var dy = oldPos.get(row.key).y - r.top;
      if (!dx && !dy) return;
      card.style.transition = 'none';
      card.style.transform = 'translate(' + dx + 'px,' + dy + 'px)';
      void card.offsetWidth;
      card.style.transition = '';
      card.style.transform = '';
    });
  }
  renderTop3();


  /* ---------------- aktivitas live (daftar bergulir di samping) ---------------- */
  // Semua event jadi satu BALOK: avatar asli + nama + keterangan berwarna
  // per jenis. Balok-baloknya ngeroll berputar kayak roda/silinder 3D:
  // balok baru masuk di depan bawah, balok lama berputar naik ke belakang
  // atas miring mengikuti lengkung roda (rotateX + perspektif per balok).
  // Jumlah balok dibatasi. Like/tap-tap dari orang yang sama digabung
  // jadi satu balok (jumlahnya naik) biar tidak banjir.
  var ACT_MAX = 8;
  var ACT_META = {
    gift:      { icon: '🎁', cls: 'act-gift' },
    follow:    { icon: '➕', cls: 'act-follow' },
    share:     { icon: '↗️', cls: 'act-share' },
    repost:    { icon: '🔁', cls: 'act-repost' },
    chat:      { icon: '💬', cls: 'act-chat' },
    join:      { icon: '👋', cls: 'act-join' },
    like:      { icon: '❤️', cls: 'act-like' },
    subscribe: { icon: '⭐', cls: 'act-subscribe' },
  };
  function activityText(ev) {
    var count = Number(ev.count) || 0;
    switch (ev.kind) {
      case 'gift': {
        var gift = ev.gift_name || 'Gift';
        var x = count > 1 ? ' x' + count : '';
        var d = ev.diamonds ? ' (' + ev.diamonds + ' 💎)' : '';
        return 'mengirim ' + gift + x + d;
      }
      case 'follow': return 'mulai mengikuti';
      case 'share': return 'membagikan live';
      case 'repost': return 'me-repost live';
      case 'chat': {
        var text = String(ev.text || '').trim();
        if (text.length > 80) text = text.slice(0, 80) + '…';
        return text ? '“' + text + '”' : 'berkomentar';
      }
      case 'join': return 'bergabung';
      case 'like': return 'tap-tap layar' + (count > 0 ? ' x' + count : '');
      case 'subscribe': return ev.text ? String(ev.text) : 'berlangganan';
      default: return '';
    }
  }
  function activityAvatar(ev) {
    var wrap = document.createElement('div');
    wrap.className = 'act-avatar';
    var fallback = document.createElement('span');
    fallback.className = 'act-initials';
    fallback.textContent = initials(ev.name);
    wrap.appendChild(fallback);
    var urls = [ev.avatar_url || ev.avatarUrl || ev.avatar]
      .concat(ev.avatar_fallback_urls || ev.avatarUrls || [])
      .filter(function (u) { return typeof u === 'string' && /^https:\/\//.test(u); });
    if (urls.length) {
      var img = document.createElement('img');
      img.alt = '';
      img.referrerPolicy = 'no-referrer';
      var idx = 0;
      img.onerror = function () {
        idx += 1;
        if (idx < urls.length) img.src = urls[idx];
        else img.remove(); // inisial tetap tampil
      };
      img.src = urls[0];
      wrap.appendChild(img);
    }
    return wrap;
  }
  function fillActivityRow(row, ev) {
    var meta = ACT_META[ev.kind] || { icon: '•', cls: 'act-other' };
    row.className = 'act-row ' + meta.cls;
    row.textContent = '';
    var dot = document.createElement('span');
    dot.className = 'act-dot';
    dot.setAttribute('aria-hidden', 'true');
    row.appendChild(dot);
    row.appendChild(activityAvatar(ev));
    var body = document.createElement('div');
    body.className = 'act-body';
    var name = document.createElement('span');
    name.className = 'act-name';
    name.textContent = ev.name || 'Penonton';
    body.appendChild(name);
    var desc = document.createElement('span');
    desc.className = 'act-desc';
    desc.textContent = ' ' + meta.icon + ' ' + activityText(ev);
    body.appendChild(desc);
    row.appendChild(body);
    if (ev.simulated) {
      var badge = document.createElement('span');
      badge.className = 'act-sim';
      badge.textContent = 'SIMULASI';
      row.appendChild(badge);
    }
  }

  // Susun balok mengikuti lengkung roda + putaran terus-menerus:
  // roda berputar pelan tanpa henti (bukan cuma saat event masuk),
  // balok bergantian lewat posisi depan/tengah lalu berputar ke
  // belakang atas dan kembali lagi. Event baru ngeroll masuk ke
  // depan tanpa me-reset fase roda (reset bikin roda kelihatan diam
  // klo event datang beruntun, mis. 4 event tes sekaligus).
  // Ringan: maks 8 balok, transform/opacity saja, satu interval
  // 33ms yang berhenti klo daftar kosong/overlay sembunyi.
  // Putaran roda adalah fitur utama overlay ini (pesanan Dudu:
  // selalu berputar), jadi TIDAK dimatikan oleh efek idle
  // "Tanpa efek" maupun prefers-reduced-motion Windows — dua hal
  // itu dulu bikin balok tampil diam total tanpa keterangan.
  // Efek idle tetap mengatur glow/float/shine wadahnya saja.
  // Penggeraknya setInterval, bukan requestAnimationFrame: di
  // browser source offscreen rAF bisa tidak pernah jalan, interval
  // tetap jalan (paling lambat ter-throttle 1 detik, fase tetap
  // maju mengikuti waktu asli jadi tetap kelihatan ngeroll).
  var ACT_SLOT_MS = 2400; // satu balok lewat depan tiap ±2,4 detik
  var actPhase = 0;       // posisi putaran roda (dalam satuan slot)
  var actAlign = 0;       // sisa putaran cepat biar balok baru sampai depan
  var actTimer = null;
  var actLastTs = null;
  var actPitchPx = 0;     // jarak antar balok terukur (px), bukan tebakan vmin
  function activitySpinning() {
    return enabled('activity');
  }
  function measureActivityPitch(list) {
    var live = [...list.children].filter(function (el) {
      return el.dataset && el.dataset.kind && !el.classList.contains('fading');
    });
    if (live.length >= 2) {
      var pitch = Math.abs(live[1].offsetTop - live[0].offsetTop);
      if (pitch > 4) actPitchPx = pitch;
    } else if (live.length === 1 && live[0].offsetHeight > 4) {
      actPitchPx = live[0].offsetHeight * 1.15;
    }
    if (!actPitchPx) actPitchPx = Math.max(28, window.innerHeight * 0.09);
    return actPitchPx;
  }
  function layoutActivity(list, phaseOverride) {
    // Roda teks persis video acuan: satu baris di tengah paling gede
    // + nyala (titik indikator ikut menyala), baris atas/bawahnya
    // makin kecil, miring rotateX mengikuti lengkung roda, memudar.
    var live = [...list.children].filter(function (el) {
      return el.dataset && el.dataset.kind && !el.classList.contains('fading');
    });
    var n = live.length;
    if (!n) return;
    var box = document.getElementById('activity');
    var height = (list.clientHeight || (box && box.clientHeight) || window.innerHeight * 0.5);
    var pitch = Math.max(26, height / 4.6); // 5 baris kelihatan: tengah +-2
    var phase = typeof phaseOverride === 'number' ? phaseOverride : actPhase;
    live.forEach(function (el, i) {
      var slot = n - 1 - i; // 0 = event terbaru
      el.classList.toggle('act-old', slot > 4);
      var off;
      if (n === 1) {
        // Satu baris pun tetap ngayun halus di tengah, tidak diam mati.
        off = Math.sin(phase * Math.PI * 2) * 0.12;
      } else {
        off = slot - (phase % n);
        off = ((off % n) + n) % n;
        if (off > n / 2) off -= n; // -n/2..n/2, 0 = tengah
      }
      var a = Math.abs(off);
      var scale = Math.max(0.52, 1.3 - a * 0.27);
      el.style.transform =
        'translateY(calc(-50% + ' + (off * pitch).toFixed(1) + 'px)) rotateX(' +
        (-off * 18).toFixed(1) + 'deg) scale(' + scale.toFixed(3) + ')';
      el.style.opacity = String(Math.max(0, 1 - a * 0.36));
      el.style.zIndex = String(20 - Math.round(a));
      el.classList.toggle('act-center', a < 0.5);
    });
  }
  function stopActivitySpin() {
    if (actTimer) clearInterval(actTimer);
    actTimer = null;
    actLastTs = null;
  }
  function tickActivity() {
    var list = document.getElementById('activity-list');
    var box = document.getElementById('activity');
    if (!list || !activitySpinning() || (box && box.classList.contains('hidden'))) {
      stopActivitySpin(); // dinyalakan lagi saat overlay tampil/event baru
      return;
    }
    var live = [...list.children].filter(function (el) {
      return el.dataset && el.dataset.kind && !el.classList.contains('fading');
    });
    if (!live.length) { stopActivitySpin(); return; }
    var now = performance.now();
    if (actLastTs === null) actLastTs = now;
    // Fase maju mengikuti waktu asli (cap 1 detik buat jaga-jaga
    // interval ter-throttle), jadi roda tidak pernah melambat diam.
    var dt = Math.min(1000, Math.max(0, now - actLastTs));
    actLastTs = now;
    actPhase += dt / ACT_SLOT_MS;
    // Balok baru: roda muter maju lebih cepat sampai balok baru
    // sampai posisi depan (fase kelipatan jumlah balok), tanpa
    // lompat/reset — event beruntun bikin roda terus ngeroll,
    // bukan snap balik ke posisi diam.
    if (actAlign > 0) {
      var extra = Math.min(actAlign, (dt / 1000) * 1.6);
      actPhase += extra;
      actAlign -= extra;
    }
    layoutActivity(list);
  }
  function startActivitySpin() {
    if (actTimer || !activitySpinning()) return;
    actLastTs = null;
    actTimer = setInterval(tickActivity, 33);
    tickActivity(); // langsung gerak, tidak nunggu interval pertama
  }
  window.addEventListener('resize', function () {
    var list = document.getElementById('activity-list');
    if (list && enabled('activity')) {
      actPitchPx = 0;
      measureActivityPitch(list);
      layoutActivity(list);
    }
  });
  actReady = true;
  function addActivity(ev) {
    if (!enabled('activity') || !ACT_META[ev.kind]) return;
    var list = document.getElementById('activity-list');
    if (!list) return;
    var userKey = String(ev.user_id || ev.name || 'penonton');
    // Like/tap-tap spam: gabung ke baris like orang yang sama yang
    // masih tampil, jumlahnya diakumulasi, barisnya bump — tidak banjir.
    if (ev.kind === 'like') {
      var existingLike = [...list.children].find(function (row) {
        return row.dataset && row.dataset.kind === 'like' &&
               row.dataset.user === userKey &&
               !row.classList.contains('fading');
      });
      if (existingLike) {
        var total = (Number(existingLike.dataset.count) || 0) + (Number(ev.count) || 1);
        existingLike.dataset.count = String(total);
        fillActivityRow(existingLike, Object.assign({}, ev, { count: total }));
        existingLike.classList.remove('act-bump');
        void existingLike.offsetWidth;
        existingLike.classList.add('act-bump');
        setTimeout(function () {
          existingLike.classList.remove('act-bump');
          layoutActivity(list);
        }, 480);
        startActivitySpin();
        showPersistent('activity');
        return;
      }
    }
    [...list.children].forEach(function (el) {
      if (!el.dataset || !el.dataset.kind) el.remove(); // "Menunggu aktivitas…"
    });
    var row = document.createElement('div');
    row.dataset.kind = ev.kind;
    row.dataset.user = userKey;
    if (ev.kind === 'like') row.dataset.count = String(Number(ev.count) || 1);
    fillActivityRow(row, ev);
    // Balok baru mulai transparan, lalu roda muter maju (actAlign)
    // sampai balok baru di posisi depan: balok lama tidak lompat,
    // fase roda tidak di-reset, putaran jalan terus.
    // Tanpa kelas transisi transform: transisi yang di-restart tiap
    // tick interval bikin balok kelihatan membeku.
    row.style.opacity = '0';
    list.appendChild(row);
    void row.offsetWidth; // kunci opacity awal sebelum layout dipasang
    actPitchPx = 0;
    measureActivityPitch(list);
    // Batas balok: yang paling lama berputar pergi ke belakang atas.
    var live = [...list.children].filter(function (el) {
      return el.dataset && el.dataset.kind && !el.classList.contains('fading');
    });
    while (live.length > ACT_MAX) {
      var old = live.shift();
      old.classList.add('fading', 'act-enter');
      old.style.transform = 'rotateX(82deg) translateY(-4vmin) translateZ(-16vmin) scale(.8)';
      old.style.opacity = '0';
      (function (el) {
        setTimeout(function () { el.remove(); }, EXIT_MS + 140);
      })(old);
    }
    var liveNow = [...list.children].filter(function (el) {
      return el.dataset && el.dataset.kind && !el.classList.contains('fading');
    }).length;
    actAlign = liveNow > 1 ? (liveNow - (actPhase % liveNow)) % liveNow : 0;
    layoutActivity(list);
    showPersistent('activity'); // sekalian menyalakan putaran roda
    startActivitySpin();
  }


  /* ---------------- branding roda teks ---------------- */
  // Teks-teks (4-10 baris, bisa diedit di Properties) tersusun kayak
  // roda vertikal: bergeser otomatis gantian, yang di tengah menyala
  // besar warna tema, tetangganya miring memudar mengikuti lengkung.
  // Ringan: maks 10 teks, transform/opacity saja, interval 33ms yang
  // berhenti klo overlay sembunyi (durasi habis). Putaran adalah
  // fungsi utama overlay ini, jadi jalan terus seperti roda Aktivitas.
  var BRAND_DEFAULTS = ['DWDA DEV', 'LIVE GAME', 'JASA APLIKASI',
                        'ANDROID NATIVE', 'WEBSITE', 'DESKTOP'];
  function parseBrandTexts(raw) {
    var texts = String(raw || '').split('|')
      .map(function (s) { return s.trim().slice(0, 40); })
      .filter(Boolean)
      .slice(0, 10);
    // Minimal 4 baris: kurang dari itu dilengkapi bawaan yang belum ada.
    for (var i = 0; texts.length < 4 && i < BRAND_DEFAULTS.length; i++) {
      if (texts.indexOf(BRAND_DEFAULTS[i]) === -1) texts.push(BRAND_DEFAULTS[i]);
    }
    return texts.length ? texts : BRAND_DEFAULTS.slice();
  }
  var brandTexts = parseBrandTexts(params.get('brand'));
  var brandWheel = document.getElementById('branding-wheel');
  var brandItems = brandTexts.map(function (text) {
    var el = document.createElement('div');
    el.className = 'brand-item';
    el.textContent = text;
    if (brandWheel) brandWheel.appendChild(el);
    return el;
  });
  var BRAND_STEP_MS = 2200; // satu teks di tengah tiap ±2,2 detik
  var brandPhase = 0;       // posisi roda (satuan baris, boleh pecahan)
  var brandTimer = null;
  var brandLastTs = null;
  function layoutBranding(phaseOverride) {
    var n = brandItems.length;
    if (!n || !brandWheel) return;
    var phase = typeof phaseOverride === 'number' ? phaseOverride : brandPhase;
    // Pitch mengikuti tinggi wadah: 5 baris kelihatan (tengah +-2).
    var pitch = Math.max(24, brandWheel.clientHeight / 4.6);
    brandItems.forEach(function (el, i) {
      var off = i - phase;
      off = ((off % n) + n) % n;
      if (off > n / 2) off -= n; // -n/2..n/2, 0 = tengah
      var a = Math.abs(off);
      // Teks panjang diperkecil otomatis biar tidak kepotong samping.
      if (!el.dataset.fit) {
        var w = el.scrollWidth;
        el.dataset.fit = w > 0
          ? String(Math.min(1, (brandWheel.clientWidth * 0.94) / w))
          : '1';
      }
      var scale = Math.max(0.55, 1.28 - a * 0.26) * Number(el.dataset.fit);
      el.style.transform =
        'translateY(calc(-50% + ' + (off * pitch).toFixed(1) + 'px)) rotateX(' +
        (-off * 17).toFixed(1) + 'deg) scale(' + scale.toFixed(3) + ')';
      el.style.opacity = String(Math.max(0, 1 - a * 0.34));
      el.style.zIndex = String(20 - Math.round(a));
      el.classList.toggle('brand-center', a < 0.5);
    });
  }
  function tickBranding() {
    var box = document.getElementById('branding');
    if (!enabled('branding') || (box && box.classList.contains('hidden'))) {
      stopBrandingSpin(); // dinyalakan lagi saat overlay tampil lagi
      return;
    }
    var now = performance.now();
    if (brandLastTs === null) brandLastTs = now;
    var dt = Math.min(1000, Math.max(0, now - brandLastTs));
    brandLastTs = now;
    // Diam di tengah sebentar, lalu geser halus ke teks berikutnya:
    // 55% waktu diam, sisanya bergerak dengan easing.
    var t = (now % BRAND_STEP_MS) / BRAND_STEP_MS;
    var move = t < 0.55 ? 0 : (t - 0.55) / 0.45;
    var eased = move * move * (3 - 2 * move); // smoothstep
    brandPhase = Math.floor(now / BRAND_STEP_MS) + eased;
    layoutBranding();
  }
  function stopBrandingSpin() {
    if (brandTimer) clearInterval(brandTimer);
    brandTimer = null;
    brandLastTs = null;
  }
  function startBrandingSpin() {
    if (brandTimer || !enabled('branding')) return;
    brandLastTs = null;
    brandTimer = setInterval(tickBranding, 33);
    tickBranding();
  }
  window.addEventListener('resize', function () {
    if (!enabled('branding')) return;
    brandItems.forEach(function (el) { delete el.dataset.fit; });
    layoutBranding();
  });
  if (enabled('branding')) {
    layoutBranding(0);
    startBrandingSpin();
  }

  /* ---------------- chat ---------------- */
  var chatBox = document.getElementById('chat');
  function dismissChat(msg) {
    if (msg.classList.contains('fading')) return;
    msg.classList.add('fading', 'exit-' + anim.exit);
    setTimeout(function () { msg.remove(); }, reducedMotion ? 0 : EXIT_MS + 80);
  }
  function addChat(name, text) {
    if (!enabled('chat') || !text) return;
    // FLIP ringan (maks 6 pesan): pesan lama bergeser naik halus,
    // bukan lompat, saat pesan baru masuk di bawah.
    var before = reducedMotion ? [] : [...chatBox.children]
      .filter(function (el) { return !el.classList.contains('fading'); })
      .map(function (el) { return { el: el, top: el.getBoundingClientRect().top }; });
    var msg = document.createElement('div');
    msg.className = 'chat-msg enter-' + anim.enter;
    var who = document.createElement('span');
    who.className = 'who';
    who.textContent = name || 'Penonton';
    msg.appendChild(who);
    msg.appendChild(document.createTextNode(': ' + text));
    chatBox.appendChild(msg);
    before.forEach(function (item) {
      var delta = item.top - item.el.getBoundingClientRect().top;
      if (!delta) return;
      item.el.style.transition = 'none';
      item.el.style.transform = 'translateY(' + delta + 'px)';
      void item.el.offsetWidth;
      item.el.style.transition = '';
      item.el.style.transform = '';
    });
    var live = [...chatBox.children]
      .filter(function (el) { return !el.classList.contains('fading'); });
    while (live.length > 6) dismissChat(live.shift());
    showPersistent('chat');
    setTimeout(function () { dismissChat(msg); }, anim.dur > 0 ? anim.dur * 1000 : 9000);
  }

  /* ---------------- particles (ringan, dibatasi) ---------------- */
  var canvas = document.getElementById('particles');
  var ctx = canvas.getContext('2d');
  var particles = [];
  var rafId = null;
  function sizeCanvas() {
    canvas.width = window.innerWidth;
    canvas.height = window.innerHeight;
  }
  window.addEventListener('resize', sizeCanvas);
  sizeCanvas();
  var COLORS = ['#ff2ea6', '#00e5ff', '#ffd700', '#7CFC00', '#ffffff'];
  function burst(count) {
    if (reducedMotion) return;
    var cap = 90; // batas keras partikel hidup
    for (var i = 0; i < count && particles.length < cap; i++) {
      particles.push({
        x: canvas.width / 2 + (Math.random() - 0.5) * canvas.width * 0.3,
        y: canvas.height * 0.45,
        vx: (Math.random() - 0.5) * 9,
        vy: -(3 + Math.random() * 7),
        size: 4 + Math.random() * 7,
        color: COLORS[(Math.random() * COLORS.length) | 0],
        life: 70 + Math.random() * 50,
        rot: Math.random() * Math.PI,
        vr: (Math.random() - 0.5) * 0.3,
      });
    }
    if (!rafId) rafId = requestAnimationFrame(tickParticles);
  }
  function tickParticles() {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    particles = particles.filter(function (p) { return p.life > 0; });
    particles.forEach(function (p) {
      p.x += p.vx; p.y += p.vy; p.vy += 0.22; p.life -= 1; p.rot += p.vr;
      ctx.save();
      ctx.translate(p.x, p.y);
      ctx.rotate(p.rot);
      ctx.globalAlpha = Math.min(1, p.life / 40);
      ctx.fillStyle = p.color;
      ctx.fillRect(-p.size / 2, -p.size / 2, p.size, p.size * 0.62);
      ctx.restore();
    });
    rafId = particles.length ? requestAnimationFrame(tickParticles) : null;
    if (!rafId) ctx.clearRect(0, 0, canvas.width, canvas.height);
  }

  /* ---------------- suara pop (WebAudio) ---------------- */
  var audioCtx = null;
  function popSound(big) {
    try {
      if (!audioCtx) {
        var AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) return;
        audioCtx = new AC();
      }
      if (audioCtx.state === 'suspended') audioCtx.resume();
      var t = audioCtx.currentTime;
      var notes = big ? [523.25, 659.25, 783.99, 1046.5] : [659.25, 987.77];
      notes.forEach(function (freq, i) {
        var osc = audioCtx.createOscillator();
        var gain = audioCtx.createGain();
        osc.type = 'sine';
        osc.frequency.setValueAtTime(freq, t + i * 0.09);
        osc.frequency.exponentialRampToValueAtTime(freq * 1.5, t + i * 0.09 + 0.08);
        gain.gain.setValueAtTime(0.0001, t + i * 0.09);
        gain.gain.exponentialRampToValueAtTime(big ? 0.22 : 0.14, t + i * 0.09 + 0.02);
        gain.gain.exponentialRampToValueAtTime(0.0001, t + i * 0.09 + 0.28);
        osc.connect(gain).connect(audioCtx.destination);
        osc.start(t + i * 0.09);
        osc.stop(t + i * 0.09 + 0.3);
      });
    } catch (e) { /* audio diblokir browser: overlay tetap jalan diam */ }
  }

  /* ---------------- alert queue ---------------- */
  var alertBox = document.getElementById('alert');
  var alertCard = document.getElementById('alert-card');
  var alertQueue = [];
  var alertShowing = false;
  var ICONS = { gift: '🎁', follow: '➕', share: '↗️' };

  function alertText(ev) {
    if (ev.kind === 'gift') {
      var gift = ev.gift_name || 'Gift';
      var count = ev.count > 1 ? ' x' + ev.count : '';
      var diamonds = ev.diamonds ? ' (' + ev.diamonds + ' 💎)' : '';
      return 'mengirim ' + gift + count + diamonds;
    }
    if (ev.kind === 'follow') return 'mulai mengikuti!';
    if (ev.kind === 'share') return 'membagikan live ini!';
    return '';
  }

  function showNextAlert() {
    var ev = alertQueue.shift();
    if (!ev) { alertShowing = false; return; }
    alertShowing = true;
    var big = ev.kind === 'gift' && (ev.diamonds >= 100 || ev.count >= 10);
    document.getElementById('alert-badge').classList.toggle('hidden', !ev.simulated);
    var img = document.getElementById('alert-img');
    var icon = document.getElementById('alert-icon');
    var imgUrl = ev.gift_image || ev.image_url || '';
    if (typeof imgUrl === 'string' && /^https:\/\//.test(imgUrl)) {
      img.src = imgUrl;
      img.classList.remove('hidden');
      icon.classList.add('hidden');
      img.onerror = function () {
        img.classList.add('hidden');
        icon.classList.remove('hidden');
      };
    } else {
      img.classList.add('hidden');
      icon.classList.remove('hidden');
      icon.textContent = ICONS[ev.kind] || '🎉';
    }
    document.getElementById('alert-name').textContent = ev.name || 'Penonton';
    document.getElementById('alert-text').textContent = alertText(ev);
    alertCard.className = big ? 'big' : '';
    alertBox.classList.remove('hidden');
    // Animasi masuk pilihan pengguna (default pop = membesar-mantul),
    // lalu efek idle selama alert tampil.
    applyEnter(alertCard);
    alertCard.classList.add('shown'); // ikon/nama tetap beranimasi
    setTimeout(function () { applyIdle(alertCard); }, reducedMotion ? 0 : ENTER_MS);
    burst(big ? 70 : 34);
    popSound(big);
    var holdMs = anim.dur > 0 ? anim.dur * 1000 : (big ? 6500 : 3800);
    setTimeout(function () {
      applyExit(alertCard, function () {
        alertBox.classList.add('hidden');
        alertCard.classList.remove('shown', 'leave');
        showNextAlert();
      });
    }, holdMs);
  }

  function queueAlert(ev) {
    if (!enabled('alert')) return;
    if (alertQueue.length >= 12) alertQueue.shift(); // jangan menumpuk
    alertQueue.push(ev);
    if (!alertShowing) showNextAlert();
  }

  /* ---------------- event masuk ---------------- */
  function handleEvent(ev) {
    if (!ev || typeof ev.kind !== 'string') return;
    if (ev.kind === 'gift') {
      var diamonds = Number(ev.diamonds) || 0;
      var key = ev.user_id || ev.name || 'penonton';
      var row = gifters.get(key) || { name: ev.name || 'Penonton', diamonds: 0 };
      row.name = ev.name || row.name;
      row.diamonds += diamonds;
      // Avatar asli dari event aplikasi (avatar_url/avatar_fallback_urls);
      // nama field lain diterima juga biar tahan beda jalur event.
      var avatar = ev.avatar_url || ev.avatarUrl || ev.avatar || '';
      if (typeof avatar === 'string' && /^https:\/\//.test(avatar)) row.avatar = avatar;
      var fallbacks = ev.avatar_fallback_urls || ev.avatarUrls || [];
      if (Array.isArray(fallbacks) && fallbacks.length) row.avatarFallbacks = fallbacks;
      gifters.set(key, row);
      if (enabled('topgifter')) { renderTopGifter(key); showPersistent('topgifter'); }
      if (enabled('top3')) { renderTop3(key); showPersistent('top3'); }
      goalTotal += diamonds;
      if (enabled('goal')) { renderGoal(); showPersistent('goal'); }
      showPersistent('ticker');
      queueAlert(ev);
    } else if (ev.kind === 'follow' || ev.kind === 'share') {
      queueAlert(ev);
    } else if (ev.kind === 'chat') {
      addChat(ev.name, ev.text);
    }
    // Daftar Aktivitas Live: SEMUA jenis event jadi baris bergulir —
    // komen, gift, follow, share, repost, bergabung, tap-tap, subscribe.
    // (Repost ditampilkan klo event-nya datang; aplikasi saat ini belum
    // menerima data repost dari live, jadi barisnya muncul hanya bila
    // sumber event menyediakannya.)
    addActivity(ev);
  }

  /* ---------------- SSE same-origin + reconnect backoff ---------------- */
  var retryMs = 1000;
  var source = null;
  function connect() {
    // Relatif terhadap halaman plugin: /overlay/<id>/index.html -> /overlay/<id>/events
    source = new EventSource('events');
    source.onmessage = function (msg) {
      retryMs = 1000;
      try { handleEvent(JSON.parse(msg.data)); } catch (e) { /* abaikan */ }
    };
    source.onerror = function () {
      source.close();
      setTimeout(connect, retryMs);
      retryMs = Math.min(15000, retryMs * 2);
    };
  }
  connect();

  /* ---------------- test / simulasi ---------------- */
  var DEMO = [
    { kind: 'gift', name: 'Sinta Simulasi', gift_name: 'Rose', count: 1, diamonds: 1 },
    { kind: 'follow', name: 'Penonton Simulasi' },
    { kind: 'gift', name: 'Sultan Simulasi', gift_name: 'Galaxy', count: 1, diamonds: 1000 },
    { kind: 'share', name: 'Teman Simulasi' },
    { kind: 'chat', name: 'Chat Simulasi', text: 'Halo! Ini contoh chat simulasi.' },
    { kind: 'join', name: 'Baru Simulasi' },
    { kind: 'like', name: 'Tap Simulasi', count: 25 },
    { kind: 'repost', name: 'Repost Simulasi' },
  ];
  var demoIdx = 0;
  function runDemo() {
    var ev = DEMO[demoIdx % DEMO.length];
    demoIdx += 1;
    // Minta server menyuntikkan ke kanal overlay (berlabel simulated:true).
    // Kalau endpoint tidak ada, tampilkan lokal saja — tetap berlabel.
    fetch('../test', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(ev),
    }).catch(function () {
      handleEvent(Object.assign({ simulated: true }, ev));
    });
  }
  // Tombol Test tidak ditampilkan di overlay (biar tidak ikut ke penonton);
  // simulasi dipicu dari Properties di aplikasi lewat POST /overlay/test.
  // Untuk uji otomatis (DOM-stub): pengaturan yang sedang dipakai.
  window.__dwdaAnim = anim;
  window.__dwdaBranding = { texts: brandTexts, theme: theme, bg: bg, font: font, parse: parseBrandTexts,
    layout: layoutBranding, phase: function () { return brandPhase; },
    tick: tickBranding, timerOn: function () { return !!brandTimer; } };
  window.__dwdaTop3 = { render: renderTop3, gifters: gifters, handleEvent: handleEvent };
  window.__dwdaActivity = { add: addActivity, text: activityText, max: ACT_MAX, layout: layoutActivity, spinning: activitySpinning, phase: function () { return actPhase; }, tick: tickActivity, timerOn: function () { return !!actTimer; } };
  if (params.get('test') === '1') {
    setTimeout(runDemo, 800);
    setInterval(runDemo, 5000);
  }
})();
