// Helper functions injected into external pages in yab PWA mode.
(function () {
  if (window.__yabHelpersLoaded) return;
  window.__yabHelpersLoaded = true;

  let hideTimer = null;
  let badge = null;

  function getBadge() {
    if (badge && document.body.contains(badge)) return badge;

    badge = document.createElement('div');
    badge.id = '__yab-zoom-badge';
    badge.style.cssText = [
      'position: fixed',
      'top: 16px',
      'right: 16px',
      'background: rgba(32, 33, 36, 0.9)',
      'color: #fff',
      'padding: 6px 12px',
      'border-radius: 16px',
      'font-family: system-ui, -apple-system, sans-serif',
      'font-size: 13px',
      'font-weight: 500',
      'box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25)',
      'z-index: 2147483647',
      'opacity: 0',
      'pointer-events: none',
      'transition: opacity 0.2s ease',
    ].join(';');

    (document.body || document.documentElement).appendChild(badge);
    return badge;
  }

  window.__yabShowZoom = function (percent) {
    const el = getBadge();
    el.textContent = percent + '%';
    el.style.opacity = '1';

    clearTimeout(hideTimer);
    hideTimer = setTimeout(function () {
      el.style.opacity = '0';
    }, 2000);
  };
})();
