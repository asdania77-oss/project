'use strict';

// Preload for offscreen Browser Source windows (contextIsolation: true, nodeIntegration: false, sandbox: true).
// 1. Forces document.visibilityState='visible', document.hidden=false, and document.hasFocus()=true
//    in the page's MAIN WORLD before overlay scripts (e.g. SociaBuzz) inspect page visibility.
// 2. Injects transparent html/body background CSS at document-start so initial navigation never
//    flashes an opaque white rectangle before dom-ready completes.
// 3. Reports rate-limited DOM/animation/media activity over IPC so idle transparent alert overlays
//    can pause native capture and wake within milliseconds when a donation arrives.

const { ipcRenderer, webFrame } = require('electron');

const INIT_OVERRIDE_JS = `(() => {
  try {
    const defineVisible = (target) => {
      if (!target) return;
      try {
        Object.defineProperty(target, 'visibilityState', {
          configurable: true,
          get: () => 'visible',
        });
      } catch {}
      try {
        Object.defineProperty(target, 'hidden', {
          configurable: true,
          get: () => false,
        });
      } catch {}
      try {
        Object.defineProperty(target, 'webkitVisibilityState', {
          configurable: true,
          get: () => 'visible',
        });
      } catch {}
      try {
        Object.defineProperty(target, 'webkitHidden', {
          configurable: true,
          get: () => false,
        });
      } catch {}
      try {
        Object.defineProperty(target, 'hasFocus', {
          configurable: true,
          value: () => true,
        });
      } catch {}
    };
    defineVisible(typeof Document !== 'undefined' ? Document.prototype : null);
    defineVisible(typeof document !== 'undefined' ? document : null);
    if (typeof document !== 'undefined') {
      const injectTransparentStyle = () => {
        try {
          if (document.getElementById('__ttl_transparent_bg')) return;
          const style = document.createElement('style');
          style.id = '__ttl_transparent_bg';
          style.textContent =
            'html, body { background: transparent !important; background-color: transparent !important; overflow: hidden !important; }';
          (document.head || document.documentElement)?.appendChild(style);
        } catch {}
      };
      injectTransparentStyle();
      document.addEventListener('DOMContentLoaded', injectTransparentStyle, { once: true });
      if (typeof Event === 'function') {
        try {
          document.dispatchEvent(new Event('visibilitychange'));
        } catch {}
      }
    }
  } catch {}
})();`;

try {
  const res = webFrame.executeJavaScript(INIT_OVERRIDE_JS);
  if (res && typeof res.catch === 'function') {
    res.catch(() => {});
  }
} catch {}

(() => {
  const ACTIVITY_CHANNEL = 'ttl-browser-activity';
  const ACTIVITY_THROTTLE_MS = 250;
  let lastActivitySentAt = 0;
  let observerAttached = false;

  const notifyActivity = () => {
    const now = Date.now();
    if (now - lastActivitySentAt < ACTIVITY_THROTTLE_MS) return;
    lastActivitySentAt = now;
    try {
      ipcRenderer.send(ACTIVITY_CHANNEL);
    } catch {}
  };

  const attachObserver = () => {
    if (observerAttached) return;
    const root = typeof document !== 'undefined' ? document.documentElement : null;
    if (!root || typeof MutationObserver !== 'function') return;
    observerAttached = true;
    try {
      const observer = new MutationObserver(notifyActivity);
      observer.observe(root, {
        childList: true,
        subtree: true,
        attributes: true,
        characterData: true,
      });
    } catch {
      observerAttached = false;
    }
  };

  try {
    if (typeof document !== 'undefined') {
      attachObserver();
      document.addEventListener('DOMContentLoaded', attachObserver, { once: true });
      for (const evtName of ['animationstart', 'transitionstart', 'play', 'playing', 'loadeddata', 'canplay']) {
        document.addEventListener(evtName, notifyActivity, { capture: true, passive: true });
      }
    }
    if (typeof window !== 'undefined') {
      for (const evtName of ['animationstart', 'transitionstart', 'play', 'playing', 'loadeddata', 'canplay']) {
        window.addEventListener(evtName, notifyActivity, { capture: true, passive: true });
      }
    }
  } catch {}
})();
