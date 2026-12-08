// The startup splash in the colours of the Jarvis layout, before the app itself has loaded (index.html). Same test as
// shell/App.tsx: the desktop app or its browser mode, not an automated run, and Classic not picked in View > Layout.
(function () {
  try {
    if (!(window.__TAURI_INTERNALS__ || /[?&]bs=/.test(location.search)) || navigator.webdriver || /[?&]e2e\b/.test(location.search)) return;
    if (JSON.parse(localStorage.getItem('bs.prefs') || '{}').layout === 'classic') return;
  } catch (e) { /* storage blocked or unreadable: the default layout is Jarvis */ }
  var s = document.getElementById('splash');
  s.style.background = '#00050A';
  s.innerHTML = '<div style="text-align:center;color:#00DDFF;font:600 15px \'JetBrains Mono\',monospace;letter-spacing:.3em">'
    + '<svg width="150" height="150" viewBox="-50 -50 100 100" fill="none" stroke="#00DDFF" aria-hidden="true">'
    + '<circle r="46" stroke-dasharray="3 5" opacity=".5"/><circle r="38" opacity=".3"/><circle r="27" stroke-width="2"/><circle r="14" fill="#00DDFF" fill-opacity=".25"/></svg>'
    + '<div style="margin-top:22px;padding-left:.3em">JARVIS</div></div>';
})();
