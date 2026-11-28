"""Pure helpers for the Vimmer avatar runner (numpy only, no torch), so they can be unit-tested anywhere."""
import numpy as np

LIP_IDX = (6, 12, 14, 17, 19, 20)
# LivePortrait implicit keypoints moved by its expression editor's blink/eyeball and eyebrow controls
EYE_IDX = (11, 13, 15, 16)
BROW_IDX = (1, 2)


def square_frame(box, img_w, img_h, scale=2.4, down=0.12):
    """Square head-and-shoulders frame around a face box (x0, y0, x1, y1), in pixels.

    The face (forehead to chin) takes about 1/scale of the frame height; the frame centre sits
    `down` x side below the face centre so the shoulders show. The square may extend past the
    photo; the caller pads. Returns (x0, y0, side) as ints.
    """
    x0, y0, x1, y1 = box
    fw, fh = x1 - x0, y1 - y0
    side = max(fw, fh) * scale
    # never larger than needed to show the whole photo's short side twice over
    side = min(side, 2.0 * max(img_w, img_h))
    cx = (x0 + x1) / 2.0
    cy = (y0 + y1) / 2.0 + down * side
    return int(round(cx - side / 2)), int(round(cy - side / 2)), max(int(round(side)), 1)


def visible_square(box, img_w, img_h, frame, min_share=0.6, down=0.05):
    """The part of a square_frame worth showing: (x0, y0, side) in photo pixels, inside `frame`.

    The model wants the face small in its input (square_frame), so a photo cut close to the head
    gets a made-up border. The clip should not show that border: this is the largest square
    inside both the frame and the photo, placed around the face (its centre `down` x side below
    the face centre, moved up to keep the hair in as long as the chin keeps some room). It never gets smaller than min_share x the frame, so the face still fits;
    a photo tighter than that keeps some (softened) border. When the photo covers the whole
    frame the result is the frame itself."""
    fx, fy, fside = frame
    x0, y0, x1, y1 = box
    side = int(min(fside, max(min(img_w, img_h), int(np.ceil(min_share * fside)))))

    def clamp(p, lo_photo, hi_photo, lo_frame):
        if hi_photo - lo_photo >= side:
            p = min(max(p, lo_photo), hi_photo - side)
        else:  # the photo is narrower than the square: share the border between both sides
            p = (lo_photo + hi_photo - side) / 2.0
        return int(round(min(max(p, lo_frame), lo_frame + fside - side)))

    vx = clamp((x0 + x1) / 2.0 - side / 2.0, 0, img_w, fx)
    fh = y1 - y0
    vy = (y0 + y1) / 2.0 + down * side - side / 2.0
    vy = min(vy, y0 - 0.45 * fh)            # keep the hair in (the face box starts at the forehead)
    vy = max(vy, y1 + 0.08 * side - side)   # but the chin, with room to open the mouth, comes first
    return vx, clamp(vy, 0, img_h, fy), side


def _box_blur(a, r):
    """Box blur of an HxWxC float array with radius r (edge-clamped), via cumulative sums."""
    if r < 1:
        return a
    for axis in (0, 1):
        n = a.shape[axis]
        pad = [(0, 0)] * a.ndim
        pad[axis] = (r + 1, r)
        c = np.cumsum(np.pad(a, pad, mode="edge"), axis=axis, dtype=np.float64)
        hi = np.take(c, np.arange(n) + 2 * r + 1, axis=axis)
        lo = np.take(c, np.arange(n), axis=axis)
        a = ((hi - lo) / (2 * r + 1)).astype(np.float32)
    return a


def crop_padded(img, x0, y0, side, soften=0.10, feather=0.02):
    """Crop a side x side square at (x0, y0) from an HxWxC uint8 image.

    Where the square reaches past the photo, the missing border continues the photo's edge
    pixels, and that made-up part is blurred: fully from `soften` x side outside the photo,
    blending in from `feather` x side inside it so no seam shows. Unblurred edge replication
    (the first version) drew hard streaks below a photo that ends at the shoulders; blurred, the
    shoulders and the background just carry on softly."""
    h, w = img.shape[:2]
    pad_l, pad_t = max(0, -x0), max(0, -y0)
    pad_r, pad_b = max(0, x0 + side - w), max(0, y0 + side - h)
    if not (pad_l or pad_t or pad_r or pad_b):
        return img[y0:y0 + side, x0:x0 + side]
    padded = np.pad(img, ((pad_t, pad_b), (pad_l, pad_r), (0, 0)), mode="edge")
    crop = padded[y0 + pad_t:y0 + pad_t + side, x0 + pad_l:x0 + pad_l + side].astype(np.float32)
    # distance (px) of every pixel from the photo's rectangle, shrunk by the feather on padded sides
    inset = feather * side
    ys = np.arange(side, dtype=np.float32)[:, None]
    xs = np.arange(side, dtype=np.float32)[None, :]
    dx = np.zeros_like(xs)
    dy = np.zeros_like(ys)
    if pad_l:
        dx = np.maximum(dx, (pad_l + inset) - xs)
    if pad_r:
        dx = np.maximum(dx, xs - (side - 1 - pad_r - inset))
    if pad_t:
        dy = np.maximum(dy, (pad_t + inset) - ys)
    if pad_b:
        dy = np.maximum(dy, ys - (side - 1 - pad_b - inset))
    t = np.clip(np.hypot(dx, dy) / max(soften * side, 1.0), 0.0, 1.0)
    t = (t * t * (3 - 2 * t))[:, :, None]  # smoothstep
    r = max(int(round(0.03 * side)), 1)
    blurred = _box_blur(_box_blur(_box_blur(crop, r), r), r)
    return np.clip(np.rint(crop + (blurred - crop) * t), 0, 255).astype(np.uint8)


def moving_mean(values, window):
    """Centred moving average along axis 0 with the window shrunk at the edges.
    window <= 0 or >= len means the plain clip mean for every frame."""
    v = np.asarray(values, dtype=np.float64)
    n = v.shape[0]
    if window <= 0 or window >= n:
        return np.broadcast_to(v.mean(axis=0), v.shape).copy()
    half = window // 2
    c = np.concatenate([np.zeros((1,) + v.shape[1:]), np.cumsum(v, axis=0)], axis=0)
    out = np.empty_like(v)
    for i in range(n):
        a, b = max(0, i - half), min(n, i + half + 1)
        out[i] = (c[b] - c[a]) / (b - a)
    return out


def orthonormalize(m):
    """Nearest rotation matrix (SVD) for each 3x3 matrix in m (..., 3, 3)."""
    u, _, vt = np.linalg.svd(m)
    r = u @ vt
    det = np.linalg.det(r)
    if np.any(det < 0):
        u = u.copy()
        u[det < 0, :, -1] *= -1
        r = u @ vt
    return r


def pose_refs(rots, ts, scales, mode="window", window=200):
    """Per-frame reference pose for the relative head motion.

    JoyVASA drives the head relative to frame 0 of the sampled motion. On long clips the sampled
    pose wanders, so the head drifts (the trial saw it look down after ~30 s). Here the reference is
      - "frame0": frame 0 (upstream behaviour),
      - "mean":   the clip mean (like the expression fix),
      - "window": a centred moving mean over `window` frames, which removes slow drift and keeps
                  the faster nods and turns.
    rots: (N, 3, 3); ts: (N, 3); scales: (N,). Returns (R_ref (N,3,3), t_ref (N,3), s_ref (N,)).
    """
    rots = np.asarray(rots, dtype=np.float64).reshape(-1, 3, 3)
    ts = np.asarray(ts, dtype=np.float64).reshape(len(rots), -1)
    scales = np.asarray(scales, dtype=np.float64).reshape(len(rots))
    n = len(rots)
    if mode == "frame0":
        return (np.repeat(rots[:1], n, 0), np.repeat(ts[:1], n, 0), np.repeat(scales[:1], n, 0))
    w = 0 if mode == "mean" else int(window)
    return (orthonormalize(moving_mean(rots, w)), moving_mean(ts, w), moving_mean(scales, w))


def pitch_deg(r):
    """Pitch (x-axis rotation) of rotation matrices, degrees; for drift diagnostics only."""
    r = np.asarray(r).reshape(-1, 3, 3)
    return np.degrees(np.arcsin(np.clip(-r[:, 1, 2], -1, 1)))


def pause_gate(samples, sr, fps, n_frames, min_pause=3, rel=0.02, ramp=5):
    """Per-frame weight in 0..1: 1 inside pauses of the speech, 0 while there is sound.

    The motion model leaves the mouth half open in pauses when they are digital silence (as in
    Kokoro's speech). The runner uses this weight to bring the lips back to the photo's own
    mouth there. A frame is quiet when its RMS is below `rel` x the clip's loud level (95th
    percentile); only runs of at least `min_pause` quiet frames count; the edges ramp over `ramp`
    frames, so the mouth closes just after the sound ends and starts to open just before it
    resumes."""
    x = np.asarray(samples, dtype=np.float64).reshape(-1)
    hop = sr / float(fps)
    rms = np.zeros(n_frames)
    for i in range(n_frames):
        seg = x[int(round(i * hop)):int(round((i + 1) * hop))]
        rms[i] = np.sqrt(np.mean(seg * seg)) if len(seg) else 0.0
    loud = np.percentile(rms, 95) if n_frames else 0.0
    quiet = rms <= rel * loud if loud > 0 else np.ones(n_frames, dtype=bool)
    gate = np.zeros(n_frames)
    i = 0
    while i < n_frames:
        if quiet[i]:
            j = i
            while j < n_frames and quiet[j]:
                j += 1
            if j - i >= min_pause:
                gate[i:j] = 1.0
            i = j
        else:
            i += 1
    return moving_mean(gate, ramp) if 1 < ramp < n_frames else gate


def gaussian_smooth(values, sigma):
    """Zero-phase Gaussian smoothing along axis 0 (edges reflected). sigma in frames; <= 0 is a no-op.

    The sampled motion carries frame-to-frame jitter (a trembling mouth and face); the whole clip is
    known up front, so a centred filter removes it without any lag."""
    v = np.asarray(values, dtype=np.float64)
    if sigma <= 0 or v.shape[0] < 2:
        return v.copy()
    r = max(1, int(np.ceil(3.0 * sigma)))
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / float(sigma)) ** 2)
    k /= k.sum()
    n = v.shape[0]
    idx = np.arange(-r, n + r)
    period = 2 * (n - 1)
    idx = np.abs(np.mod(idx, period))
    idx = np.where(idx >= n, period - idx, idx)  # reflect without repeating the edge sample
    padded = v[idx]
    out = np.zeros_like(v)
    for j, w in enumerate(k):
        out += w * padded[j:j + n]
    return out


def blink_curve(n_frames, fps, seed=0, min_gap=2.5, max_gap=5.5, close=0.08, hold=0.04, open_=0.16):
    """Per-frame eyelid closure in 0..1 with natural-looking blinks.

    People blink every few seconds, quickly down and a bit slower back up (~0.3 s in all). The
    motion model's own blinks are weak, which is a big part of why a talking photo looks stared-at.
    Blink times are random in [min_gap, max_gap] seconds apart, reproducible from `seed`."""
    rng = np.random.default_rng(seed)
    out = np.zeros(n_frames)
    c, h, o = close * fps, hold * fps, open_ * fps
    t = rng.uniform(0.6, max_gap) * fps
    while t < n_frames:
        start = t
        for i in range(int(np.floor(start)), min(n_frames, int(np.ceil(start + c + h + o)) + 1)):
            x = i - start
            if x < 0:
                y = 0.0
            elif x < c:
                y = x / c
            elif x < c + h:
                y = 1.0
            else:
                y = max(0.0, 1.0 - (x - c - h) / o)
            y = y * y * (3 - 2 * y)
            out[i] = max(out[i], y)
        t += rng.uniform(min_gap, max_gap) * fps
    return out


# ---- Video source (a real "idle talking" clip + MuseTalk lip sync) ----

VIDEO_EXTS = (".mp4", ".mov", ".m4v", ".webm", ".mkv", ".avi")
# MediaPipe face-mesh points standing in for the 68-point landmarks MuseTalk's crop is built on
MP_NOSE_MID = 195   # ~ 68-pt 29, the middle of the nose bridge
MP_CHIN = 152       # ~ 68-pt 8
MP_FACE_OVAL = (10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377,
                152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109)


def is_video(path):
    return str(path).lower().endswith(VIDEO_EXTS)


def musetalk_box(mesh, margin=0.04):
    """MuseTalk's face crop (x1, y1, x2, y2) from a 478-point MediaPipe mesh.

    MuseTalk (preprocessing.get_landmark_and_bbox, v1.5) takes the face width from the jaw line,
    the bottom at the chin plus a small margin, and the top as far above the mid nose as the chin
    is below it, so the mouth sits in the lower half of its 256x256 input."""
    m = np.asarray(mesh, dtype=np.float64)
    oval = m[list(MP_FACE_OVAL)]
    chin = m[MP_CHIN, 1]
    nose = m[MP_NOSE_MID, 1]
    half = chin - nose
    x1, x2 = oval[:, 0].min(), oval[:, 0].max()
    return np.array([x1, nose - half, x2, chin + margin * (2 * half)])


def video_square(boxes, img_w, img_h, scale=2.4, down=0.12):
    """One fixed square (x0, y0, side) for the whole clip, inside the video frame.

    Built like square_frame around the median face box, then shrunk to the frame's short side and
    moved inside it: a real video has no made-up border, and the camera does not move."""
    b = np.nanmedian(np.asarray(boxes, dtype=np.float64), axis=0)
    x0, y0, side = square_frame(b, img_w, img_h, scale=scale, down=down)
    side = min(side, img_w, img_h)
    cx, cy = x0 + side / 2.0, y0 + side / 2.0
    cx = (b[0] + b[2]) / 2.0 if x0 < 0 or x0 + side > img_w else cx
    x = int(round(min(max(cx - side / 2.0, 0), img_w - side)))
    y = int(round(min(max(y0, 0), img_h - side)))
    return x, y, int(side)


def pingpong(i, n):
    """Source frame for output frame i when an n-frame clip is played forward, backward, forward...
    so a clip shorter than the speech loops without a jump."""
    if n <= 1:
        return 0
    p = 2 * (n - 1)
    k = i % p
    return k if k < n else p - k


def fill_gaps(boxes):
    """Boxes (N, 4) with NaN rows (no face found) filled from the nearest found frame."""
    b = np.asarray(boxes, dtype=np.float64).copy()
    ok = ~np.isnan(b).any(axis=1)
    if not ok.any():
        return None
    idx = np.flatnonzero(ok)
    for i in np.flatnonzero(~ok):
        b[i] = b[idx[np.argmin(np.abs(idx - i))]]
    return b
