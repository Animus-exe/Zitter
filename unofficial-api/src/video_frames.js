// Evaluated only in WKContentWorld.defaultClientWorld. The reader never
// receives DOM controls or URLs. Only a guarded frame request reads pixels.
const selectionKey = Symbol.for('dev.zitter.selectedVideo');
const playerKey = Symbol.for('dev.zitter.videoPlayback');
const sameSource = (entry, video) => {
  if (!(video instanceof HTMLVideoElement)) return false;
  const source = video.currentSrc || video.src;
  if (!/^blob:https:\/\/x\.com\/[A-Za-z0-9_-]{1,128}$/.test(source)) return false;
  // A virtualized post can reuse the same video node for a different clip.
  // Match the probe's fingerprint without keeping a copy of its blob URL.
  let h = 14695981039346656037n;
  for (let i = 0; i < source.length; i++) {
    h = BigInt.asUintN(64, (h ^ BigInt(source.charCodeAt(i))) * 1099511628211n);
  }
  return entry.sourceHash === h.toString(16);
};
// At most one notification is armed, and only by a foreground sample. It
// retains a timing token, never a player, a node or a frame. Some WebKit
// versions throttle notifications for an offscreen view. Fall back to the
// playback clock if no notification arrives within a source frame or two.
const markPresented = signal => () => {
  signal.pending = null;
  signal.ready = true;
};
const waitingForFrame = (player, video) => {
  if (typeof video.requestVideoFrameCallback !== 'function' ||
      typeof video.cancelVideoFrameCallback !== 'function' ||
      video.paused || video.ended) return false;
  const signal = player.signal ||= {pending: null, ready: false, at: -Infinity};
  const now = performance.now();
  if (signal.pending === null) {
    try { signal.pending = video.requestVideoFrameCallback(markPresented(signal)); }
    catch { return false; }
  }
  if (signal.ready) {
    signal.ready = false;
    signal.at = now;
  } else if (player.stamp !== undefined && now - signal.at < 45) return true;
  return false;
};
const clearSignal = (player, video) => {
  if (video && player.signal?.pending != null) {
    try { video.cancelVideoFrameCallback(player.signal.pending); } catch {}
  }
  player.signal = null;
};
const release = player => {
  if (!player || globalThis[playerKey] !== player) return;
  delete globalThis[playerKey];
  player.frame = null;
  player.lastJpeg = null;
  const entry = player.entry;
  if (globalThis[selectionKey] === entry) delete globalThis[selectionKey];
  if (player.canvas) player.canvas.width = 0;
  const video = entry.video.deref();
  clearSignal(player, video);
  // Only stop a clip that this player started, never a replacement.
  if (sameSource(entry, video) && !video.paused) video.pause();
};
const capture = (player, video) => {
  const width = video.videoWidth, height = video.videoHeight;
  // On macOS the decoder counters can arrive in batches, seconds apart.
  // The playback clock still advances while those counters are unchanged.
  const stamp = video.currentTime;
  if (player.stamp === stamp || waitingForFrame(player, video)) return null;
  const ratio = Math.min(1, 720 / width, 450 / height);
  const w = Math.max(1, Math.floor(width * ratio));
  const h = Math.max(1, Math.floor(height * ratio));
  const canvas = player.canvas ||= document.createElement('canvas');
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  // WebKit's origin and protected-content checks are authoritative. A
  // tainted canvas terminates the session instead of trying another path.
  const context = player.context ||= canvas.getContext('2d', {alpha: false});
  context.drawImage(video, 0, 0, w, h);
  const jpeg = canvas.toDataURL('image/jpeg', 0.78);
  const prefix = 'data:image/jpeg;base64,';
  if (!jpeg.startsWith(prefix) || jpeg.length <= prefix.length || jpeg.length > 1048576) {
    throw new Error('unavailable');
  }
  player.stamp = stamp;
  // The clock can advance several times per source frame. Do not ship
  // duplicate images to Rust, even on a high refresh rate display.
  if (player.lastJpeg === jpeg) return null;
  player.lastJpeg = jpeg;
  return jpeg.slice(prefix.length);
};
// Keep the reusable entry point outside the per-command scope. It retains
// guard code and binding only, never a strong reference to a post or video.
const readFrame = () => run(true);
const run = frame => {
  const selected = globalThis[selectionKey];
  let result = 'unavailable';
  let checked = false;
  try {
    result = verify((request, row, video) => {
      checked = true;
      if (!selected || selected.id !== request.id || !video?.isConnected || !row?.isConnected ||
          selected.video.deref() !== video || selected.row.deref() !== row || !sameSource(selected, video)) return 'missing';
      if (video.mediaKeys || video.webkitKeys || video.srcObject || video.error) return 'unavailable';
      let player = globalThis[playerKey];
      const current = player && player.binding === binding && player.entry === selected;
      if (!current) {
        if (request.command !== 'start') return 'missing';
        release(player);
        player = globalThis[playerKey] = {binding, entry: selected, attempt: 0, frame: readFrame};
      }
      if (player.failed) return 'unavailable';
      const duration = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 0;
      let image = null;
      switch (request.command) {
        case 'start':
        case 'play': {
          if (request.command === 'start') {
            if (current) break;
            video.muted = true;
          }
          const attempt = ++player.attempt;
          video.play().catch(() => {
            if (player.attempt === attempt) player.failed = true;
          });
          break;
        }
        case 'frame':
          if (video.seeking || video.readyState < 2 || !video.videoWidth || !video.videoHeight) return 'pending';
          image = capture(player, video);
          break;
        case 'mute':
          video.muted = request.value;
          break;
        case 'seek':
          if (!duration || request.value > duration) return 'pending';
          clearSignal(player, video);
          video.currentTime = request.value;
          player.stamp = undefined;
          player.lastJpeg = null;
          break;
        case 'pause':
        case 'stop':
          player.attempt++;
          video.pause();
          if (request.command === 'stop') release(player);
          else clearSignal(player, video);
          break;
        default:
          return 'unavailable';
      }
      return JSON.stringify({
        image, time: Number.isFinite(video.currentTime) ? video.currentTime : 0, duration,
        paused: video.paused, muted: video.muted, ended: video.ended
      });
    }, frame);
  } catch {
    result = 'unavailable';
  }
  if (result === 'ambiguous' || (!checked && result === 'pending')) result = 'missing';
  if (result === 'account' || result === 'missing' || result === 'unavailable') {
    const player = globalThis[playerKey];
    if (player?.binding === binding) release(player);
  }
  return result;
};
return run(false);
