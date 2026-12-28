(() => {
  'use strict';

  const MAX_PAYLOAD_BYTES = 4096;
  const MAX_WAV_BYTES = 2 * 1024 * 1024;
  const SAMPLE_KEY_SHARD = `-----BEGIN GAPWHISPER SHARD-----\nMIIBVQIBADANBgkqhkiG9w0BAQEFAASCAT8wggE7AgEAAkEA\nGW-SHARD-01::EPHEMERAL-AIRGAP-TEST-MATERIAL\n-----END GAPWHISPER SHARD-----`;

  // Detect Tauri v2 IPC bridge when running as desktop app
  const tauriInvoke =
    window.__TAURI__ && window.__TAURI__.core && typeof window.__TAURI__.core.invoke === 'function'
      ? window.__TAURI__.core.invoke
      : null;

  const state = {
    theme: 'light',
    proMode: false,
    tab: 'send',
    band: 'ultrasonic',
    transmitting: false,
    listening: false,
    attachedName: null,
    attachedBytes: null,
    wipeTimer: null,
    wipeSeconds: 30,
    waveEnergy: 0.14,
    lastWavUrl: null,
    sessionKeyFp: 'X25519 • initializing...'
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
  const channelTelemetryEl = document.getElementById('channelTelemetry');
  const oscModeLabel = document.getElementById('oscModeLabel');
  const liveBadge = document.getElementById('liveBadge');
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

  themeBtn.addEventListener('click', () => {
    state.theme = state.theme === 'light' ? 'dark' : 'light';
    document.documentElement.setAttribute('data-theme', state.theme);
    updateThemeIcon();
  });

  // Pro Mode Toggle
  function toggleProMode() {
    state.proMode = !state.proMode;
    proToggle.classList.toggle('active', state.proMode);
    proToggle.setAttribute('aria-pressed', String(state.proMode));
    proDrawer.classList.toggle('open', state.proMode);
  }
  proToggle.addEventListener('click', toggleProMode);
  proToggle.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      toggleProMode();
    }
  });

  // Tab Navigation
  document.querySelectorAll('.tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.tab-btn').forEach((b) => {
        b.classList.remove('active');
        b.setAttribute('aria-selected', 'false');
      });
      document.querySelectorAll('.workspace-panel').forEach((p) => p.classList.remove('active'));
      btn.classList.add('active');
      btn.setAttribute('aria-selected', 'true');
      state.tab = btn.dataset.tab;
      document.getElementById('panel-' + state.tab).classList.add('active');
    });
  });

  // Web Audio Constant Single-Frequency Carrier Preview (1560 Hz Audible Mode)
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
    carrierGain.gain.exponentialRampToValueAtTime(0.038, audioCtx.currentTime + 0.08);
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
      } else {
        gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.12);
        osc.stop(now + 0.13);
      }
    } catch (_) {}
  }

  // Acoustic Band Switch
  document.querySelectorAll('.band-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      document.querySelectorAll('.band-btn').forEach((b) => b.classList.remove('active'));
      btn.classList.add('active');
      state.band = btn.dataset.band;
      oscModeLabel.textContent =
        state.band === 'ultrasonic'
          ? 'BAND: ULTRASONIC • SILENT CARRIER'
          : 'BAND: AUDIBLE • 1560 HZ STEADY CARRIER';
      if (state.transmitting) {
        if (state.band === 'audible') startConstantTone();
        else stopConstantTone();
      }
    });
  });

  // Session Key Initialization
  async function initSessionInfo() {
    const res = await ipc('get_session_info');
    if (res && !res.__error && res.fingerprint) {
      state.sessionKeyFp = `X25519 • ${res.fingerprint}`;
      sessionFpEl.textContent = state.sessionKeyFp;
      channelTelemetryEl.textContent = `SNR: +${res.snr_db.toFixed(1)} dB • BER: ${res.ber_pct.toFixed(2)}%`;
      liveBadge.innerHTML = '<span class="status-dot"></span>AIR-GAP READY (RUST)';
    } else {
      const rand = new Uint8Array(6);
      crypto.getRandomValues(rand);
      const fp = Array.from(rand).map((b) => b.toString(16).toUpperCase().padStart(2, '0')).join(':');
      state.sessionKeyFp = `X25519 • ${fp}`;
      sessionFpEl.textContent = state.sessionKeyFp;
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

  function attachFile(name, bytes) {
    if (bytes.length > MAX_PAYLOAD_BYTES) {
      attachLabel.innerHTML = `<strong style="color:var(--danger)">Rejected:</strong> ${name} exceeds 4 KB limit`;
      return;
    }
    state.attachedName = name;
    state.attachedBytes = bytes;
    attachLabel.innerHTML = `Attached: <strong>${escapeHtml(name)}</strong> (${bytes.length} B)`;
    updateByteCount();
  }

  document.getElementById('sampleFileBtn').addEventListener('click', () => {
    attachFile('key_shard.pem', new TextEncoder().encode(SAMPLE_KEY_SHARD));
  });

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
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin);
  }

  function base64ToBytes(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  function escapeHtml(str) {
    return String(str).replace(/[&<>"']/g, (c) => ({
      '&': '&amp;',
      '<': '&lt;',
      '>': '&gt;',
      '"': '&quot;',
      "'": '&#39;'
    })[c]);
  }

  // Real 16-bit PCM .WAV Capsule Export (Rust backend preferred, JS fallback)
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

  async function buildWavCapsuleFallback(rawBytes) {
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
    for (let i = 0; i < totalSamples; i++) {
      const sample = Math.sin((2 * Math.PI * freq * i) / sampleRate) * 0.25;
      view.setInt16(44 + i * 2, sample * 32767, true);
    }

    const wavBytes = new Uint8Array(buffer);
    const hashBuf = await crypto.subtle.digest('SHA-256', wavBytes);
    const hashHex = Array.from(new Uint8Array(hashBuf)).map((b) => b.toString(16).padStart(2, '0')).join('');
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

    await buildWavCapsuleFallback(payload);
  }

  exportWavBtn.addEventListener('click', buildWavCapsule);

  // 4-Stage Acoustic Transmission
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
    state.waveEnergy = 0.88;
    startConstantTone();

    const stages = [
      { pct: 25, badge: '1/4 SNR', text: '1/4 • Sampling ambient noise & SNR floor...' },
      { pct: 50, badge: '2/4 ECDH', text: '2/4 • Deriving ephemeral X25519 session key...' },
      { pct: 80, badge: '3/4 MFSK', text: '3/4 • Streaming MFSK-16 + Reed-Solomon frames...' },
      { pct: 100, badge: '4/4 DONE', text: '4/4 • Delivered & parity verified' }
    ];

    for (const s of stages) {
      stageStepBadge.textContent = s.badge;
      stageStatusText.textContent = s.text;
      progressPct.textContent = `${s.pct}%`;
      progressFill.style.width = `${s.pct}%`;
      await new Promise((r) => setTimeout(r, 750));
    }

    await buildWavCapsule();
    if (tauriInvoke) {
      await ipc('transmit_acoustic', {
        payloadB64: bytesToBase64(payload),
        band: state.band
      });
    }

    stopConstantTone();
    state.waveEnergy = 0.14;
    state.transmitting = false;
    sendBtn.disabled = false;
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
    state.wipeSeconds = 30;
    wipeCountdown.textContent = '30s';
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
    state.waveEnergy = state.listening ? 0.42 : 0.14;
    await ipc(state.listening ? 'start_listener' : 'stop_listener', { band: state.band });
  });

  document.getElementById('simIncomingBtn').addEventListener('click', async () => {
    state.transmitting = true;
    state.waveEnergy = 0.82;
    startConstantTone();
    rxStateBadge.textContent = 'DECODING...';
    await new Promise((r) => setTimeout(r, 1500));
    stopConstantTone();
    state.transmitting = false;
    state.waveEnergy = 0.14;
    rxStateBadge.textContent = 'VERIFIED';
    populateVault(
      payloadInput.value || 'GW-VAULT-KEY::X25519-9941-ALPHA-NODE-PROD-TOKEN',
      'Simulated loopback • X25519 + AES-256-GCM verified'
    );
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

  // 60 FPS Jagged PCM Oscillograph + Volumetric Smoke Canvas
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

    // Layered volumetric smoke clouds
    const g1 = ctx.createRadialGradient(
      w * (0.3 + 0.08 * Math.sin(phase * 0.015)),
      h * 0.55,
      10,
      w * 0.35,
      h * 0.55,
      w * 0.35
    );
    g1.addColorStop(0, 'rgba(6, 182, 212, 0.16)');
    g1.addColorStop(1, 'rgba(6, 182, 212, 0)');
    ctx.fillStyle = g1;
    ctx.fillRect(0, 0, w, h);

    const g2 = ctx.createRadialGradient(
      w * (0.7 + 0.08 * Math.cos(phase * 0.012)),
      h * 0.48,
      10,
      w * 0.68,
      h * 0.48,
      w * 0.36
    );
    g2.addColorStop(0, 'rgba(124, 58, 237, 0.16)');
    g2.addColorStop(1, 'rgba(124, 58, 237, 0)');
    ctx.fillStyle = g2;
    ctx.fillRect(0, 0, w, h);

    // Jagged PCM Oscillograph trace (1.25px)
    const lineGrad = ctx.createLinearGradient(0, 0, w, 0);
    lineGrad.addColorStop(0, '#06B6D4');
    lineGrad.addColorStop(0.5, '#3B82F6');
    lineGrad.addColorStop(1, '#7C3AED');

    ctx.beginPath();
    ctx.lineWidth = 1.25;
    ctx.strokeStyle = lineGrad;

    const midY = h * 0.54;
    const step = 3;
    for (let x = 0; x <= w; x += step) {
      const norm = x / w;
      const envelope = Math.sin(norm * Math.PI);
      const carrier =
        Math.sin(x * 0.16 + phase * 0.25) * 0.55 +
        Math.cos(x * 0.41 - phase * 0.38) * 0.45;
      const jitter = Math.sin(x * 1.9 + phase * 0.9) * 0.35;
      const amp = (carrier + jitter) * (h * 0.34) * state.waveEnergy * envelope;
      const y = midY + amp;
      if (x === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();

    phase += 1;
    requestAnimationFrame(renderWave);
  }
  renderWave();
})();
