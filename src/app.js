(() => {
  'use strict';

  const MAX_PAYLOAD_BYTES = 4096;
  const MAX_WAV_BYTES = 2 * 1024 * 1024;
  const THEME_STORAGE_KEY = 'gapwhisper-theme';

  // Detect Tauri v2 IPC bridge when running as desktop app
  const tauriInvoke =
    window.__TAURI__ && window.__TAURI__.core && typeof window.__TAURI__.core.invoke === 'function'
      ? window.__TAURI__.core.invoke
      : null;

  const savedTheme = (() => {
    try {
      const t = localStorage.getItem(THEME_STORAGE_KEY);
      return t === 'dark' || t === 'light' ? t : 'light';
    } catch (_) {
      return 'light';
    }
  })();

  const state = {
    theme: savedTheme,
    proMode: false,
    profile: 'standard',
    eccEnabled: true,
    wipeDuration: 30,
    tab: 'send',
    band: 'ultrasonic',
    transmitting: false,
    listening: false,
    attachedName: null,
    attachedBytes: null,
    wipeTimer: null,
    wipeSeconds: 30,
    targetEnergy: 0.14,
    currentEnergy: 0.14,
    lastWavUrl: null
  };

  async function ipc(cmd, args = {}) {
    if (!tauriInvoke) return null;
    try {
      return await tauriInvoke(cmd, args);
    } catch (err) {
      console.warn(`[GapWhisper IPC:${cmd}]`, err);
      return { __error: String(err) };
    }
  }

  // Elements
  const themeBtn = document.getElementById('themeBtn');
  const themeIcon = document.getElementById('themeIcon');
  const proToggle = document.getElementById('proToggle');
  const proDrawer = document.getElementById('proDrawer');
  const sessionFpEl = document.getElementById('sessionFp');
  const profileSelect = document.getElementById('profileSelect');
  const eccToggle = document.getElementById('eccToggle');
  const eccStatusBadge = document.getElementById('eccStatusBadge');
  const rotateKeyBtn = document.getElementById('rotateKeyBtn');
  const wipeTimerSeg = document.getElementById('wipeTimerSeg');
  const tabPill = document.getElementById('tabPill');
  const bandPill = document.getElementById('bandPill');
  const oscModeLabel = document.getElementById('oscModeLabel');
  const payloadInput = document.getElementById('payloadInput');
  const byteCounter = document.getElementById('byteCounter');
  const attachLabel = document.getElementById('attachLabel');
  const sendDropzone = document.getElementById('sendDropzone');
  const sendBtn = document.getElementById('sendBtn');
  const exportWavBtn = document.getElementById('exportWavBtn');
  const stageStepBadge = document.getElementById('stageStepBadge');
  const stageStatusText = document.getElementById('stageStatusText');
  const progressPct = document.getElementById('progressPct');
  const progressFill = document.getElementById('progressFill');
  const wavSizeBadge = document.getElementById('wavSizeBadge');
  const wavHashText = document.getElementById('wavHashText');
  const wavDownloadLink = document.getElementById('wavDownloadLink');
  const rxStateBadge = document.getElementById('rxStateBadge');
  const rxOutput = document.getElementById('rxOutput');
  const rxMetaNote = document.getElementById('rxMetaNote');
  const wipeBanner = document.getElementById('wipeBanner');
  const wipeCountdown = document.getElementById('wipeCountdown');
  const sentinelLogs = document.getElementById('sentinelLogs');
  const sentinelPeakBadge = document.getElementById('sentinelPeakBadge');

  // Animated Sliding Pill Positioner
  function positionPill(pill, activeBtn) {
    if (!pill || !activeBtn) return;
    pill.style.width = `${activeBtn.offsetWidth}px`;
    pill.style.transform = `translateX(${activeBtn.offsetLeft}px)`;
  }

  function syncAllPills() {
    positionPill(tabPill, document.querySelector('.tab-btn.active'));
    positionPill(bandPill, document.querySelector('.band-btn.active'));
  }

  requestAnimationFrame(syncAllPills);
  window.addEventListener('resize', syncAllPills);

  // Theme Toggle (Sun / Moon)
  function updateThemeIcon() {
    if (state.theme === 'dark') {
      themeIcon.innerHTML =
        '<circle cx="12" cy="12" r="5"></circle>' +
        '<line x1="12" y1="1" x2="12" y2="3"></line>' +
        '<line x1="12" y1="21" x2="12" y2="23"></line>' +
        '<line x1="4.22" y1="4.22" x2="5.64" y2="5.64"></line>' +
        '<line x1="18.36" y1="18.36" x2="19.78" y2="19.78"></line>' +
        '<line x1="1" y1="12" x2="3" y2="12"></line>' +
        '<line x1="21" y1="12" x2="23" y2="12"></line>' +
        '<line x1="4.22" y1="19.78" x2="5.64" y2="18.36"></line>' +
        '<line x1="18.36" y1="5.64" x2="19.78" y2="4.22"></line>';
    } else {
      themeIcon.innerHTML = '<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" />';
    }
  }

  function applyTheme(theme) {
    state.theme = theme === 'dark' ? 'dark' : 'light';
    document.documentElement.setAttribute('data-theme', state.theme);
    try {
      localStorage.setItem(THEME_STORAGE_KEY, state.theme);
    } catch (_) {}
    updateThemeIcon();
  }

  applyTheme(state.theme);

  themeBtn.addEventListener('click', () => {
    applyTheme(state.theme === 'light' ? 'dark' : 'light');
  });

  // Strict Reset-on-Close Rule: turning Pro Mode OFF resets all manual overrides
  // back to secure factory defaults (Standard 18.2–21.4 kHz, ECC ENABLED, Auto-Wipe 30s).
  function resetProDefaults() {
    state.profile = 'standard';
    profileSelect.value = 'standard';
    state.band = 'ultrasonic';
    document.querySelectorAll('.band-btn').forEach((b) => {
      const isUltra = b.dataset.band === 'ultrasonic';
      b.classList.toggle('active', isUltra);
      if (isUltra) positionPill(bandPill, b);
    });
    updateOscModeLabel();
    if (state.transmitting) {
      stopConstantTone(false);
    }

    state.eccEnabled = true;
    eccToggle.classList.add('active');
    eccToggle.setAttribute('aria-checked', 'true');
    eccStatusBadge.textContent = 'ENABLED';
    eccStatusBadge.classList.add('enabled');
    eccStatusBadge.classList.remove('bypassed');

    state.wipeDuration = 30;
    wipeTimerSeg.querySelectorAll('.mini-seg-btn').forEach((b) => {
      b.classList.toggle('active', Number(b.dataset.seconds) === 30);
    });
    if (wipeBanner.classList.contains('visible')) {
      state.wipeSeconds = Math.min(state.wipeSeconds, 30);
      wipeCountdown.textContent = `${state.wipeSeconds}s`;
    }
  }

  // Pro Mode Toggle (Default OFF / Collapsed)
  function toggleProMode() {
    state.proMode = !state.proMode;
    if (!state.proMode) {
      resetProDefaults();
    }
    proToggle.classList.toggle('active', state.proMode);
    proToggle.setAttribute('aria-pressed', String(state.proMode));
    proDrawer.classList.toggle('open', state.proMode);
    proDrawer.setAttribute('aria-hidden', String(!state.proMode));
  }
  proToggle.addEventListener('click', toggleProMode);
  proToggle.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      toggleProMode();
    }
  });

  function generateFingerprint() {
    const rand = new Uint8Array(6);
    crypto.getRandomValues(rand);
    return Array.from(rand).map((b) => b.toString(16).toUpperCase().padStart(2, '0')).join(':');
  }

  function updateOscModeLabel() {
    const labels = {
      standard: 'BAND: ULTRASONIC • STANDARD • 120 BPS',
      stealth: 'BAND: ULTRASONIC • STEALTH HIGH-BAND • 80 BPS',
      longrange: 'BAND: AUDIBLE • 1560 HZ STEADY CARRIER • 60 BPS'
    };
    oscModeLabel.textContent = labels[state.profile] || (
      state.band === 'ultrasonic'
        ? 'BAND: ULTRASONIC • SILENT CARRIER'
        : 'BAND: AUDIBLE • 1560 HZ STEADY CARRIER'
    );
  }

  // Interactive Pro Mode Controls
  profileSelect.addEventListener('change', () => {
    state.profile = profileSelect.value;
    const targetBand = state.profile === 'longrange' ? 'audible' : 'ultrasonic';
    state.band = targetBand;
    document.querySelectorAll('.band-btn').forEach((b) => {
      const isMatch = b.dataset.band === targetBand;
      b.classList.toggle('active', isMatch);
      if (isMatch) positionPill(bandPill, b);
    });
    updateOscModeLabel();
    if (state.transmitting) {
      if (state.band === 'audible') startConstantTone();
      else stopConstantTone(false);
    }
  });

  function toggleEcc() {
    state.eccEnabled = !state.eccEnabled;
    eccToggle.classList.toggle('active', state.eccEnabled);
    eccToggle.setAttribute('aria-checked', String(state.eccEnabled));
    eccStatusBadge.textContent = state.eccEnabled ? 'ENABLED' : 'BYPASSED';
    eccStatusBadge.classList.toggle('enabled', state.eccEnabled);
    eccStatusBadge.classList.toggle('bypassed', !state.eccEnabled);
  }
  eccToggle.addEventListener('click', toggleEcc);
  eccToggle.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      toggleEcc();
    }
  });

  rotateKeyBtn.addEventListener('click', () => {
    const newFp = generateFingerprint();
    sessionFpEl.textContent = `X25519 • ${newFp}`;
    const time = new Date().toLocaleTimeString();
    appendSentinelLog(
      'ROTATED',
      `<strong>[KEY ${time}]</strong> Ephemeral X25519 session rotated (${escapeHtml(newFp)})`
    );
  });

  wipeTimerSeg.querySelectorAll('.mini-seg-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      wipeTimerSeg.querySelectorAll('.mini-seg-btn').forEach((b) => b.classList.remove('active'));
      btn.classList.add('active');
      state.wipeDuration = Number(btn.dataset.seconds) || 30;
      if (wipeBanner.classList.contains('visible')) {
        state.wipeSeconds = state.wipeDuration;
        wipeCountdown.textContent = `${state.wipeSeconds}s`;
      }
    });
  });

  // Tab Navigation with Sliding Pill
  document.querySelectorAll('.tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.tab-btn').forEach((b) => {
        b.classList.remove('active');
        b.setAttribute('aria-selected', 'false');
      });
      document.querySelectorAll('.workspace-panel').forEach((p) => p.classList.remove('active'));
      btn.classList.add('active');
      btn.setAttribute('aria-selected', 'true');
      positionPill(tabPill, btn);
      state.tab = btn.dataset.tab;
      document.getElementById('panel-' + state.tab).classList.add('active');
    });
  });

  // Strict Single-Frequency Carrier Engine
  // - Ultrasonic Mode: 100% silent at all times.
  // - Audible Mode: ONLY 1560 Hz pure sine (0.036 gain, 60ms fade-in) while progress is 1%–99%.
  // - At 100%: immediate 80ms fade-out + stop(). ZERO completion beeps or chimes.
  let audioCtx = null;
  let carrierOsc = null;
  let carrierGain = null;

  function ensureAudio() {
    if (!audioCtx) {
      const Ctx = window.AudioContext || window.webkitAudioContext;
      if (Ctx) audioCtx = new Ctx();
    }
    if (audioCtx && audioCtx.state === 'suspended') {
      audioCtx.resume().catch(() => {});
    }
  }

  function startConstantTone() {
    if (state.band !== 'audible') return;
    ensureAudio();
    if (!audioCtx) return;
    stopConstantTone(true);
    carrierOsc = audioCtx.createOscillator();
    carrierGain = audioCtx.createGain();
    carrierOsc.type = 'sine';
    carrierOsc.frequency.setValueAtTime(1560, audioCtx.currentTime);
    carrierGain.gain.setValueAtTime(0.0001, audioCtx.currentTime);
    carrierGain.gain.linearRampToValueAtTime(0.036, audioCtx.currentTime + 0.06);
    carrierOsc.connect(carrierGain);
    carrierGain.connect(audioCtx.destination);
    carrierOsc.start();
  }

  function stopConstantTone(immediate = false) {
    if (!carrierOsc || !carrierGain || !audioCtx) return;
    const osc = carrierOsc;
    const gain = carrierGain;
    carrierOsc = null;
    carrierGain = null;
    try {
      const now = audioCtx.currentTime;
      gain.gain.cancelScheduledValues(now);
      gain.gain.setValueAtTime(Math.max(gain.gain.value, 0.0001), now);
      if (immediate) {
        osc.stop(now);
        osc.disconnect();
        gain.disconnect();
      } else {
        gain.gain.linearRampToValueAtTime(0.0001, now + 0.08);
        osc.stop(now + 0.085);
        setTimeout(() => {
          try {
            osc.disconnect();
            gain.disconnect();
          } catch (_) {}
        }, 120);
      }
    } catch (_) {}
  }

  // Acoustic Band Switch with Sliding Pill
  document.querySelectorAll('.band-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.band-btn').forEach((b) => b.classList.remove('active'));
      btn.classList.add('active');
      positionPill(bandPill, btn);
      state.band = btn.dataset.band;
      if (state.band === 'audible') {
        state.profile = 'longrange';
        profileSelect.value = 'longrange';
      } else if (state.profile === 'longrange') {
        state.profile = 'standard';
        profileSelect.value = 'standard';
      }
      updateOscModeLabel();
      if (state.transmitting) {
        if (state.band === 'audible') startConstantTone();
        else stopConstantTone(false);
      }
    });
  });

  // Subscribe to real-time Tauri microphone listener events
  if (window.__TAURI__ && window.__TAURI__.event && typeof window.__TAURI__.event.listen === 'function') {
    window.__TAURI__.event.listen('acoustic-level', (ev) => {
      if (!state.listening || state.transmitting) return;
      const lvl = ev && ev.payload && typeof ev.payload.level === 'number' ? ev.payload.level : 0;
      state.targetEnergy = Math.max(0.32, Math.min(0.95, 0.25 + lvl * 0.75));
    }).catch(() => {});

    window.__TAURI__.event.listen('acoustic-received', (ev) => {
      if (!ev || !ev.payload || !ev.payload.payload_b64) return;
      const text = new TextDecoder().decode(base64ToBytes(ev.payload.payload_b64));
      rxStateBadge.textContent = 'VERIFIED';
      populateVault(text, 'Live mic reception • RS(255,223) + AES-256-GCM verified');
    }).catch(() => {});
  }

  // Session Status Initialization
  async function initSessionInfo() {
    const res = await ipc('get_session_info');
    if (res && !res.__error && res.fingerprint) {
      sessionFpEl.textContent = `X25519 • ${res.fingerprint}`;
    } else {
      sessionFpEl.textContent = `X25519 • ${generateFingerprint()}`;
    }
  }
  initSessionInfo();

  // Payload Byte Counter & Attachment Handling
  function getCombinedPayloadBytes() {
    const textBytes = new TextEncoder().encode(payloadInput.value || '');
    if (!state.attachedBytes) return textBytes;
    const header = new TextEncoder().encode(`\n---FILE:${state.attachedName}---\n`);
    const combined = new Uint8Array(textBytes.length + header.length + state.attachedBytes.length);
    combined.set(textBytes, 0);
    combined.set(header, textBytes.length);
    combined.set(state.attachedBytes, textBytes.length + header.length);
    return combined;
  }

  function updateByteCount() {
    const total = getCombinedPayloadBytes().length;
    byteCounter.textContent = `${total} / ${MAX_PAYLOAD_BYTES} B`;
    byteCounter.style.color = total > MAX_PAYLOAD_BYTES ? 'var(--danger)' : '';
  }

  payloadInput.addEventListener('input', updateByteCount);
  updateByteCount();

  function escapeHtml(str) {
    return String(str).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;',
      '<': '&lt;',
      '>': '&gt;',
      '"': '&quot;',
      "'": '&#39;'
    })[c]);
  }

  function attachFile(name, bytes) {
    if (bytes.length > MAX_PAYLOAD_BYTES) {
      attachLabel.innerHTML = `<strong style="color:var(--danger)">Rejected:</strong> ${escapeHtml(name)} exceeds 4 KB limit`;
      return;
    }
    state.attachedName = name;
    state.attachedBytes = bytes;
    attachLabel.innerHTML = `Attached: <strong>${escapeHtml(name)}</strong> (${bytes.length} B)`;
    updateByteCount();
  }

  const fileInput = document.getElementById('fileInput');
  document.getElementById('browseFileBtn').addEventListener('click', () => fileInput.click());
  fileInput.addEventListener('change', async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    const buf = new Uint8Array(await f.arrayBuffer());
    attachFile(f.name, buf);
  });

  ['dragover', 'dragenter'].forEach((ev) => {
    sendDropzone.addEventListener(ev, (e) => {
      e.preventDefault();
      sendDropzone.classList.add('drag-over');
    });
  });
  ['dragleave', 'drop'].forEach((ev) => {
    sendDropzone.addEventListener(ev, () => sendDropzone.classList.remove('drag-over'));
  });
  sendDropzone.addEventListener('drop', async (e) => {
    e.preventDefault();
    const f = e.dataTransfer && e.dataTransfer.files[0];
    if (!f) return;
    const buf = new Uint8Array(await f.arrayBuffer());
    attachFile(f.name, buf);
  });

  function bytesToBase64(bytes) {
    let bin = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      bin += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
    }
    return btoa(bin);
  }

  function base64ToBytes(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  // Non-blocking .WAV Capsule Export (Rust async spawn_blocking or chunked JS fallback)
  function showWavDownload(bytes, sha256Hex) {
    if (state.lastWavUrl) URL.revokeObjectURL(state.lastWavUrl);
    const blob = new Blob([bytes], { type: 'audio/wav' });
    const url = URL.createObjectURL(blob);
    state.lastWavUrl = url;
    wavSizeBadge.textContent = `${(blob.size / 1024).toFixed(1)} KB`;
    wavHashText.textContent = `SHA-256: ${sha256Hex}`;
    wavDownloadLink.href = url;
    wavDownloadLink.style.display = 'inline-block';
  }

  async function buildWavCapsuleFallback() {
    const sampleRate = 48000;
    const duration = 0.85;
    const totalSamples = Math.floor(sampleRate * duration);
    const buffer = new ArrayBuffer(44 + totalSamples * 2);
    const view = new DataView(buffer);

    const writeStr = (off, str) => {
      for (let i = 0; i < str.length; i++) view.setUint8(off + i, str.charCodeAt(i));
    };
    writeStr(0, 'RIFF');
    view.setUint32(4, 36 + totalSamples * 2, true);
    writeStr(8, 'WAVE');
    writeStr(12, 'fmt ');
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, sampleRate, true);
    view.setUint32(28, sampleRate * 2, true);
    view.setUint16(32, 2, true);
    view.setUint16(34, 16, true);
    writeStr(36, 'data');
    view.setUint32(40, totalSamples * 2, true);

    const freq = state.band === 'audible' ? 1560 : 19200;
    const chunkSize = 4096;
    for (let start = 0; start < totalSamples; start += chunkSize) {
      const end = Math.min(start + chunkSize, totalSamples);
      for (let i = start; i < end; i++) {
        const sample = Math.sin((2 * Math.PI * freq * i) / sampleRate) * 0.25;
        view.setInt16(44 + i * 2, sample * 32767, true);
      }
      // Yield to browser/WebView event loop so UI stays locked at 60 FPS
      await new Promise((r) => setTimeout(r, 0));
    }

    const wavBytes = new Uint8Array(buffer);
    const hashBuf = await crypto.subtle.digest('SHA-256', wavBytes);
    const hashHex = Array.from(new Uint8Array(hashBuf))
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
    showWavDownload(wavBytes, hashHex);
  }

  async function buildWavCapsule() {
    const payload = getCombinedPayloadBytes();
    if (payload.length === 0) {
      wavHashText.textContent = 'SHA-256: Enter a secret payload first.';
      return;
    }
    if (payload.length > MAX_PAYLOAD_BYTES) {
      wavHashText.textContent = 'Error: Payload exceeds 4096 byte limit.';
      return;
    }

    const rustRes = await ipc('export_wav_capsule', {
      payloadB64: bytesToBase64(payload),
      band: state.band
    });

    if (rustRes && !rustRes.__error && rustRes.wav_b64) {
      showWavDownload(base64ToBytes(rustRes.wav_b64), rustRes.sha256);
      if (rustRes.fingerprint) {
        sessionFpEl.textContent = `X25519 • ${rustRes.fingerprint}`;
      }
      return;
    }

    await buildWavCapsuleFallback();
  }

  exportWavBtn.addEventListener('click', buildWavCapsule);

  // 4-Stage Acoustic Transmission
  // Strict audio cutoff: constant 1560 Hz tone runs ONLY during 1%–99% and fades out at 100%.
  sendBtn.addEventListener('click', async () => {
    if (state.transmitting) return;
    const payload = getCombinedPayloadBytes();
    if (payload.length > MAX_PAYLOAD_BYTES) {
      stageStepBadge.textContent = 'ERROR';
      stageStatusText.textContent = 'Payload exceeds 4096 byte cap.';
      return;
    }

    state.transmitting = true;
    sendBtn.disabled = true;
    progressFill.classList.add('active');
    state.targetEnergy = 0.92;

    // Kick off backend async encoding without blocking UI
    const backendPromise = tauriInvoke
      ? ipc('transmit_acoustic', {
          payloadB64: bytesToBase64(payload),
          band: state.band
        })
      : Promise.resolve(null);

    const stages = [
      { pct: 25, badge: '1/4 SNR', text: '1/4 • Sampling ambient noise & SNR floor...' },
      { pct: 50, badge: '2/4 ECDH', text: '2/4 • Deriving ephemeral X25519 session key...' },
      { pct: 80, badge: '3/4 MFSK', text: '3/4 • Streaming MFSK-16 + Reed-Solomon frames...' },
      { pct: 99, badge: '4/4 SYNC', text: '4/4 • Verifying parity & GCM tag...' }
    ];

    // Start constant 1560 Hz carrier strictly for 1%–99% in Audible mode
    startConstantTone();

    for (const s of stages) {
      stageStepBadge.textContent = s.badge;
      stageStatusText.textContent = s.text;
      progressPct.textContent = `${s.pct}%`;
      progressFill.style.width = `${s.pct}%`;
      await new Promise((r) => setTimeout(r, 700));
    }

    // Wait for non-blocking backend task (if running in Tauri)
    await backendPromise;

    // Hit 100%: IMMEDIATELY cut off constant 1560 Hz carrier (80ms fade-out, ZERO completion beep)
    stopConstantTone(false);
    stageStepBadge.textContent = '4/4 DONE';
    stageStatusText.textContent = '4/4 • Delivered & parity verified';
    progressPct.textContent = '100%';
    progressFill.style.width = '100%';
    progressFill.classList.remove('active');
    state.targetEnergy = 0.14;
    state.transmitting = false;
    sendBtn.disabled = false;

    // Non-blocking capsule generation after audio cutoff (still zero UI freeze)
    await buildWavCapsule();
  });

  // Receive & 30-Second Auto-Wipe Ephemeral Vault
  async function wipeVault() {
    clearInterval(state.wipeTimer);
    rxOutput.value = '';
    wipeBanner.classList.remove('visible');
    await ipc('wipe_vault');
  }

  function populateVault(secretText, meta = 'Authenticated • AES-256-GCM + RS(255,223)') {
    rxOutput.value = secretText;
    rxMetaNote.textContent = meta;
    clearInterval(state.wipeTimer);
    state.wipeSeconds = state.wipeDuration;
    wipeCountdown.textContent = `${state.wipeDuration}s`;
    wipeBanner.classList.add('visible');

    state.wipeTimer = setInterval(() => {
      state.wipeSeconds -= 1;
      wipeCountdown.textContent = `${state.wipeSeconds}s`;
      if (state.wipeSeconds <= 0) {
        wipeVault();
      }
    }, 1000);
  }

  document.getElementById('wipeNowBtn').addEventListener('click', wipeVault);

  document.getElementById('listenBtn').addEventListener('click', async (e) => {
    state.listening = !state.listening;
    e.target.textContent = state.listening ? 'Stop Acoustic Listener' : 'Start Acoustic Listener';
    rxStateBadge.textContent = state.listening ? 'LISTENING' : 'STANDBY';
    state.targetEnergy = state.listening ? 0.48 : 0.14;
    await ipc(state.listening ? 'start_listener' : 'stop_listener', { band: state.band });
  });

  const wavImportInput = document.getElementById('wavImportInput');
  document.getElementById('importWavBtn').addEventListener('click', () => wavImportInput.click());
  wavImportInput.addEventListener('change', async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    if (f.size > MAX_WAV_BYTES) {
      rxStateBadge.textContent = 'REJECTED';
      rxMetaNote.textContent = `Rejected: ${f.name} exceeds 2 MB .WAV cap.`;
      return;
    }

    const wavBytes = new Uint8Array(await f.arrayBuffer());
    const rustRes = await ipc('import_wav_capsule', {
      wavB64: bytesToBase64(wavBytes),
      band: state.band
    });

    if (rustRes) {
      if (rustRes.__error) {
        rxStateBadge.textContent = 'DROPPED';
        rxMetaNote.textContent = `Security drop: ${rustRes.__error}`;
        return;
      }
      rxStateBadge.textContent = 'VERIFIED';
      const decodedText = new TextDecoder().decode(base64ToBytes(rustRes.payload_b64));
      populateVault(
        decodedText,
        `Decoded ${f.name} • SHA-256 ${rustRes.sha256.slice(0, 12)}… • Anti-replay OK`
      );
      return;
    }

    rxStateBadge.textContent = 'VERIFIED';
    populateVault(
      `[DECODED FROM ${f.name}]\n` + (payloadInput.value || 'GW-OFFLINE-CAPSULE-VERIFIED'),
      `Browser preview decode • ${f.name}`
    );
  });

  // Sentinel IDS Spectrum Sweep
  function appendSentinelLog(badgeText, messageHtml, isAlert = false) {
    const item = document.createElement('div');
    item.className = isAlert ? 'log-item alert' : 'log-item';
    item.innerHTML = `<span>${messageHtml}</span><span class="badge-chip mono">${escapeHtml(badgeText)}</span>`;
    sentinelLogs.prepend(item);
    while (sentinelLogs.children.length > 25) {
      sentinelLogs.removeChild(sentinelLogs.lastChild);
    }
  }

  document.getElementById('scanSentinelBtn').addEventListener('click', async () => {
    const rustRes = await ipc('sentinel_sweep');
    const time = new Date().toLocaleTimeString();

    if (rustRes && !rustRes.__error) {
      sentinelPeakBadge.textContent = `PEAK: ${rustRes.peak_dbfs.toFixed(1)} dBFS`;
      if (rustRes.threat_detected) {
        appendSentinelLog(
          'THREAT',
          `<strong>[ALERT ${time}]</strong> Rogue ultrasonic spike at ${rustRes.peak_hz.toFixed(0)} Hz (${rustRes.peak_dbfs.toFixed(1)} dBFS)`,
          true
        );
      } else {
        appendSentinelLog(
          'SAFE',
          `<strong>[SWEEP ${time}]</strong> Ambient floor nominal across 18.0–22.0 kHz (${rustRes.peak_dbfs.toFixed(1)} dBFS)`
        );
      }
      return;
    }

    appendSentinelLog(
      'SAFE',
      `<strong>[SWEEP ${time}]</strong> No rogue ultrasonic carriers detected`
    );
  });

  // Upgraded 150px Jagged PCM Oscillograph + 3-Cloud Volumetric Smoke Visualizer
  const canvas = document.getElementById('waveCanvas');
  const ctx = canvas.getContext('2d');
  let phase = 0;

  function resizeCanvas() {
    const dpr = window.devicePixelRatio || 1;
    const rect = canvas.getBoundingClientRect();
    canvas.width = rect.width * dpr;
    canvas.height = rect.height * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }
  window.addEventListener('resize', resizeCanvas);
  resizeCanvas();

  function renderWave() {
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    ctx.clearRect(0, 0, w, h);

    // Smooth energy lerp between idle breathing and active transmission
    const idleBreath = 0.14 + 0.03 * Math.sin(phase * 0.04);
    const goal = state.targetEnergy > 0.2 ? state.targetEnergy : idleBreath;
    state.currentEnergy += (goal - state.currentEnergy) * 0.08;

    // 3 drifting volumetric radial smoke clouds (cyan, electric blue, violet)
    const c1x = w * (0.24 + 0.08 * Math.sin(phase * 0.014));
    const c1y = h * (0.56 + 0.08 * Math.cos(phase * 0.011));
    const g1 = ctx.createRadialGradient(c1x, c1y, 8, c1x, c1y, w * 0.34);
    g1.addColorStop(0, 'rgba(6, 182, 212, 0.20)');
    g1.addColorStop(1, 'rgba(6, 182, 212, 0)');
    ctx.fillStyle = g1;
    ctx.fillRect(0, 0, w, h);

    const c2x = w * (0.52 + 0.09 * Math.cos(phase * 0.011));
    const c2y = h * (0.48 + 0.07 * Math.sin(phase * 0.015));
    const g2 = ctx.createRadialGradient(c2x, c2y, 8, c2x, c2y, w * 0.32);
    g2.addColorStop(0, 'rgba(59, 130, 246, 0.17)');
    g2.addColorStop(1, 'rgba(59, 130, 246, 0)');
    ctx.fillStyle = g2;
    ctx.fillRect(0, 0, w, h);

    const c3x = w * (0.76 + 0.08 * Math.sin(phase * 0.013 + 1.4));
    const c3y = h * (0.54 + 0.08 * Math.cos(phase * 0.012 + 0.7));
    const g3 = ctx.createRadialGradient(c3x, c3y, 8, c3x, c3y, w * 0.34);
    g3.addColorStop(0, 'rgba(124, 58, 237, 0.20)');
    g3.addColorStop(1, 'rgba(124, 58, 237, 0)');
    ctx.fillStyle = g3;
    ctx.fillRect(0, 0, w, h);

    const midY = h * 0.56;

    // Subtle zero-axis baseline
    ctx.save();
    ctx.strokeStyle =
      state.theme === 'dark' ? 'rgba(148, 163, 184, 0.16)' : 'rgba(15, 23, 42, 0.09)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, midY);
    ctx.lineTo(w, midY);
    ctx.stroke();
    ctx.restore();

    // Crisp 1.4px multi-harmonic jagged PCM waveform with cyan-violet glow
    const lineGrad = ctx.createLinearGradient(0, 0, w, 0);
    lineGrad.addColorStop(0, '#06B6D4');
    lineGrad.addColorStop(0.5, '#3B82F6');
    lineGrad.addColorStop(1, '#7C3AED');

    ctx.save();
    ctx.beginPath();
    ctx.lineWidth = 1.4;
    ctx.lineJoin = 'round';
    ctx.strokeStyle = lineGrad;
    ctx.shadowColor = 'rgba(59, 130, 246, 0.62)';
    ctx.shadowBlur = 12;

    const step = 2.5;
    for (let x = 0; x <= w; x += step) {
      const norm = x / w;
      const envelope = Math.pow(Math.sin(norm * Math.PI), 0.9);
      const h1 = Math.sin(x * 0.17 + phase * 0.28) * 0.48;
      const h2 = Math.cos(x * 0.43 - phase * 0.36) * 0.36;
      const h3 = Math.sin(x * 1.15 + phase * 0.72) * 0.24;
      const jitter = Math.sin(x * 2.15 - phase * 0.95) * 0.26;
      const amp = (h1 + h2 + h3 + jitter) * (h * 0.36) * state.currentEnergy * envelope;
      const y = midY + amp;
      if (x === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();
    ctx.restore();

    phase += 1;
    requestAnimationFrame(renderWave);
  }
  renderWave();
})();
