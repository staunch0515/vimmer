"""Video-source narrator: a real "idle talking" clip of the person + MuseTalk 1.5 lip sync.

The body, head, eyes and expressions all come from the recorded clip (played forward and back
when the speech is longer); MuseTalk only redraws the lower half of the face to match the speech.
Called by vimmer_avatar.py when --photo is a video file; same JSON-lines protocol.

Install layout (VIMMER_AVATAR_HOME/musetalk): MuseTalk/ (code + models/), site/ (diffusers, einops),
coreml/ (VAE on the Neural Engine, export_vae_coreml.py), cache/ (per source clip, see SourceCache).
MediaPipe replaces MuseTalk's DWPose/S3FD face detection (no mmcv/mmpose build on macOS).

Speed on an M1 (8 s of speech, 512 px): UNet on the GPU ~0.15 s/frame, VAE on the Neural Engine
~0.1 s/frame, overlapped; preparing a source frame ~0.15 s, once per clip (cached).
"""
import hashlib
import os
import queue
import subprocess
import sys
import threading
import time

import numpy as np

import avatar_math as am

BATCH = 8
CACHE_VERSION = 1


class Paths:
    def __init__(self, home):
        self.root = os.path.join(home, "musetalk")
        self.code = os.path.join(self.root, "MuseTalk")
        self.site = os.path.join(self.root, "site")
        self.models = os.path.join(self.code, "models")
        self.unet = os.path.join(self.models, "musetalkV15", "unet.pth")
        self.unet_cfg = os.path.join(self.models, "musetalkV15", "musetalk.json")
        self.whisper = os.path.join(self.models, "whisper")
        self.parse = os.path.join(self.models, "face-parse-bisent", "79999_iter.pth")
        # torchvision's current (zip) save of the ImageNet resnet18; MuseTalk names the legacy .tar
        # one, which torch.load(weights_only=True) refuses. BiSeNet's own checkpoint overwrites it.
        self.resnet = os.path.join(self.models, "face-parse-bisent", "resnet18-f37072fd.pth")
        self.coreml = os.path.join(self.root, "coreml")
        self.cache = os.path.join(self.root, "cache")

    def missing(self):
        need = [self.code, self.site, self.unet, self.unet_cfg, self.whisper, self.parse, self.resnet,
                os.path.join(self.models, "sd-vae", "config.json")]
        return [p for p in need if not os.path.exists(p)]


def iter_frames(path, fps, max_seconds):
    """(index, RGB frame) of the clip resampled to `fps`, at most max_seconds of it."""
    import cv2
    cap = cv2.VideoCapture(path)
    if not cap.isOpened():
        return
    src_fps = cap.get(cv2.CAP_PROP_FPS) or fps
    limit, n, k, want = int(max_seconds * fps), 0, 0, 0.0
    try:
        while n < limit:
            ok, f = cap.read()
            if not ok:
                break
            t = k / src_fps
            rgb = None
            while want <= t + 1e-6 and n < limit:
                rgb = cv2.cvtColor(f, cv2.COLOR_BGR2RGB) if rgb is None else rgb
                yield n, rgb
                n += 1
                want += 1.0 / fps
            k += 1
    finally:
        cap.release()


def file_digest(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()[:20]


def detect_boxes(path, fps, max_seconds, mp_model, every=1):
    """MuseTalk face boxes (N, 4) in video pixels (NaN where no face), and (W, H). Detection runs on
    a copy at most 640 px wide."""
    import cv2
    from face_mediapipe import MediaPipeFace
    face = MediaPipeFace(mp_model)
    raw, size = [], (0, 0)
    for i, f in iter_frames(path, fps, max_seconds):
        h, w = f.shape[:2]
        size = (w, h)
        if i % every:
            raw.append(np.full(4, np.nan))
            continue
        s = min(1.0, 640.0 / max(w, h))
        small = cv2.resize(f, (int(w * s), int(h * s)), interpolation=cv2.INTER_AREA) if s < 1 else f
        m = face.mesh478(small)
        raw.append(am.musetalk_box(m / s) if m is not None else np.full(4, np.nan))
    return np.array(raw).reshape(-1, 4), size


class SourceCache:
    """Per source clip (by content): the face boxes, and per output setting the prepared frames
    (MuseTalk latents, output-size face box, blend mask). Every clip of a project uses the same
    source, so only the first one pays for this. Plain .npz without pickles."""

    def __init__(self, root, digest):
        self.dir = os.path.join(root, f"v{CACHE_VERSION}-{digest}")

    def _save(self, name, arrays):
        os.makedirs(self.dir, exist_ok=True)
        tmp = os.path.join(self.dir, f".{name}.{os.getpid()}.npz")
        np.savez_compressed(tmp, **arrays)
        os.replace(tmp, os.path.join(self.dir, name + ".npz"))

    def _load(self, name):
        p = os.path.join(self.dir, name + ".npz")
        if not os.path.isfile(p):
            return None
        try:
            with np.load(p, allow_pickle=False) as z:
                return {k: z[k] for k in z.files}
        except Exception:  # a broken cache file is rebuilt
            return None

    def boxes(self, key):
        return self._load("boxes-" + key)

    def save_boxes(self, key, raw, size):
        self._save("boxes-" + key, {"raw": raw, "size": np.array(size)})

    def prepared(self, key):
        z = self._load("prep-" + key) or {}
        out = {}
        for i, lat, ob, cb in zip(z.get("idx", []), z.get("lat", []), z.get("ob", []), z.get("cb", [])):
            out[int(i)] = (lat, [int(v) for v in ob], z[f"m{int(i)}"], [int(v) for v in cb])
        return out

    def save_prepared(self, key, prep):
        idx = sorted(prep)
        arrays = {"idx": np.array(idx, dtype=np.int32),
                  "lat": np.stack([prep[i][0] for i in idx]).astype(np.float16),
                  "ob": np.array([prep[i][1] for i in idx], dtype=np.int32),
                  "cb": np.array([prep[i][3] for i in idx], dtype=np.int32)}
        for i in idx:
            arrays[f"m{i}"] = prep[i][2]
        self._save("prep-" + key, arrays)


def probe(a, emit, mp_model):
    raw, (w, h) = detect_boxes(a.photo, 2, 60, mp_model)
    if len(raw) == 0:
        emit("face", found=False, box=None, width=0, height=0, video=True)
        return 3
    ok = ~np.isnan(raw).any(axis=1)
    box = [float(v) for v in np.nanmedian(raw[ok], axis=0)] if ok.any() else None
    share = float(ok.mean())
    found = share >= 0.9
    emit("face", found=found, box=box, width=w, height=h, video=True,
         seconds=round(len(raw) / 2.0, 1), share_with_face=round(share, 2))
    return 0 if found else 2


def generate(a, emit, Fail, mp_model, home):
    t_start = time.time()
    P = Paths(home)
    miss = P.missing()
    if miss:
        raise Fail("not_installed", "MuseTalk is not installed (install_lipsync.sh): missing " + ", ".join(miss))
    emit("stage", stage="load")
    os.environ.setdefault("PYTORCH_ENABLE_MPS_FALLBACK", "1")
    os.environ.setdefault("HF_HUB_OFFLINE", "1")
    sys.path.insert(0, P.site)
    sys.path.insert(0, P.code)
    import cv2
    import torch
    if not torch.backends.mps.is_available():
        raise Fail("no_mps", "Apple-silicon GPU (MPS) not available")
    dev = torch.device("mps")
    if not os.path.isfile(a.photo):
        raise Fail("bad_video", f"cannot read video: {a.photo}", 3)
    cache = SourceCache(P.cache, file_digest(a.photo))

    # 1. Face boxes of the source clip (cached) and one fixed square around the face
    bkey = f"fps{a.fps}-max{a.max_source_seconds:g}"
    got = cache.boxes(bkey)
    if got is None:
        raw, size = detect_boxes(a.photo, a.fps, a.max_source_seconds, mp_model)
        if len(raw) == 0:
            raise Fail("bad_video", f"cannot read video: {a.photo}", 3)
        cache.save_boxes(bkey, raw, size)
    else:
        raw, size = got["raw"], tuple(int(v) for v in got["size"])
    W, H = size
    boxes = am.fill_gaps(raw)
    if boxes is None:
        raise Fail("no_face", "no face found in the video", 2)
    n_src = len(boxes)
    sx, sy, side = am.video_square(boxes, W, H, scale=a.frame_scale)
    boxes = am.gaussian_smooth(boxes, a.box_smooth)  # steady crop, no shimmering seam
    work = int(min(side, max(a.size * 2, 512)))       # MuseTalk's face crop is taken at this size
    k = work / float(side)
    emit("info", source_frames=n_src, source_size=[W, H], square=[sx, sy, side], work=work,
         face_found=round(float(np.mean(~np.isnan(raw).any(axis=1))), 3))

    # 2. Models
    dtype = torch.float32 if a.fp32 else torch.float16
    cwd = os.getcwd()
    os.chdir(P.code)  # MuseTalk resolves models/ relative to the cwd
    try:
        import functools
        from transformers import WhisperModel
        from musetalk.models.vae import VAE
        from musetalk.models.unet import UNet, PositionalEncoding
        from musetalk.utils.audio_processor import AudioProcessor
        from musetalk.utils.face_parsing import FaceParsing
        from musetalk.utils.blending import get_image_prepare_material, get_image_blending
        vae = VAE(model_path=os.path.join(P.models, "sd-vae"))
        vae.vae = vae.vae.to(dev, dtype=dtype)
        unet = UNet(unet_config=P.unet_cfg, model_path=P.unet, device=torch.device("cpu"))
        unet.model = unet.model.to(dev, dtype=dtype).eval()
        pe = PositionalEncoding(d_model=384).to(dev, dtype=dtype)
        audio_proc = AudioProcessor(feature_extractor_path=P.whisper)
        whisper = WhisperModel.from_pretrained(P.whisper).to(dev, dtype=dtype).eval()
        FaceParsing.model_init = functools.partialmethod(FaceParsing.model_init, resnet_path=P.resnet,
                                                         model_pth=P.parse)
        fp = FaceParsing(left_cheek_width=90, right_cheek_width=90)
    finally:
        os.chdir(cwd)

    class OnDevice(torch.nn.Module):  # FaceParsing feeds CPU tensors unless CUDA exists
        def __init__(self, net):
            super().__init__()
            self.net = net.to(dev)

        def forward(self, x):
            return tuple(o.float().cpu() for o in self.net(x.to(dev)))
    fp.net = OnDevice(fp.net).eval()

    # The VAE takes most of the time on an M1's GPU; its CoreML export runs ~3x faster on the
    # Neural Engine (same picture within ~1/255)
    sf = float(vae.scaling_factor)

    def enc_latents(img_bgr):  # -> (8, 32, 32) float16 numpy: masked-face latents + face latents
        return vae.get_latents_for_unet(img_bgr)[0].float().cpu().numpy().astype(np.float16)

    def dec_faces(z):  # z: (B, 4, 32, 32) float32 numpy, already / scaling_factor -> BGR uint8
        with torch.no_grad():
            img = vae.vae.decode(torch.from_numpy(z).to(dev, dtype=dtype)).sample
        img = (img.float() / 2 + 0.5).clamp(0, 1).cpu().permute(0, 2, 3, 1).numpy()
        return (img * 255).round().astype(np.uint8)[..., ::-1]

    ane = a.coreml and os.path.isdir(os.path.join(P.coreml, "vae_dec.mlpackage"))
    if ane:
        import coremltools as ct
        units = ct.ComputeUnit.CPU_AND_NE
        enc_ml = ct.models.MLModel(os.path.join(P.coreml, "vae_enc.mlpackage"), compute_units=units)
        dec_ml = ct.models.MLModel(os.path.join(P.coreml, "vae_dec.mlpackage"), compute_units=units)

        def enc_latents(img_bgr):  # noqa: F811
            out = [enc_ml.predict({"x": vae.preprocess_img(img_bgr, half_mask=half).float().cpu().numpy()})["mean"][0]
                   for half in (True, False)]  # MuseTalk: lower-half-masked face, then the whole face
            return (np.concatenate(out, axis=0) * sf).astype(np.float16)

        def dec_faces(z):  # noqa: F811
            imgs = np.stack([dec_ml.predict({"z": z[i:i + 1]})["img"][0] for i in range(len(z))])
            img = np.clip(imgs.transpose(0, 2, 3, 1) / 2 + 0.5, 0, 1)
            return (img * 255).round().astype(np.uint8)[..., ::-1]
    emit("info", vae="coreml" if ane else "mps")

    # 3. Speech -> per-frame whisper features
    emit("stage", stage="motion")
    with torch.no_grad():
        feats, n_samples = audio_proc.get_audio_feature(a.audio)
        chunks = audio_proc.get_whisper_chunk(feats, dev, dtype, whisper, n_samples, fps=a.fps,
                                              audio_padding_length_left=2, audio_padding_length_right=2)
    n = int(chunks.shape[0])
    order = [am.pingpong(i, n_src) for i in range(n)]
    used_set = set(order)
    used = sorted(used_set)
    emit("info", frames=n, loops=round(n / max(1, n_src), 2), source_frames_used=len(used))

    # 4. The source frames this clip uses, at output size; the ones not yet prepared get their
    #    latents and blend mask (cached for the next clip of the same source)
    pkey = f"{bkey}-s{a.size}-w{work}-fs{a.frame_scale:g}-bs{a.box_smooth:g}-{'ane' if ane else 'mps'}-{'f32' if a.fp32 else 'f16'}"
    prep = cache.prepared(pkey)
    todo = set(used) - set(prep)
    emit("stage", stage="prepare", total=len(todo))
    emit("info", cached_frames=len(set(used) & set(prep)))
    t_prep = time.time()
    lo_frames, done_prep = {}, 0
    s_out = a.size / float(side)
    with torch.no_grad():
        for i, f in iter_frames(a.photo, a.fps, a.max_source_seconds):
            if i > used[-1]:
                break
            if i not in lo_frames and i in used_set:
                sq = f[sy:sy + side, sx:sx + side]
                lo_frames[i] = cv2.cvtColor(cv2.resize(sq, (a.size, a.size), interpolation=cv2.INTER_AREA),
                                            cv2.COLOR_RGB2BGR)
                if i in todo:
                    hi = cv2.resize(sq, (work, work), interpolation=cv2.INTER_AREA)
                    x1, y1, x2, y2 = (boxes[i] - [sx, sy, sx, sy]) * k
                    x1, y1 = max(0, int(round(x1))), max(0, int(round(y1)))
                    x2, y2 = min(work, int(round(x2))), min(work, int(round(y2)))
                    crop = cv2.resize(hi[y1:y2, x1:x2], (256, 256), interpolation=cv2.INTER_LANCZOS4)
                    lat = enc_latents(cv2.cvtColor(crop, cv2.COLOR_RGB2BGR))
                    ob = [int(round(v * s_out / k)) for v in (x1, y1, x2, y2)]
                    mask, crop_box = get_image_prepare_material(lo_frames[i], ob, fp=fp, mode="jaw")
                    prep[i] = (lat, ob, mask, [int(v) for v in crop_box])
                    done_prep += 1
                    if done_prep % 10 == 0 or done_prep == len(todo):
                        emit("progress", stage="prepare", done=done_prep, total=len(todo))
    if todo:
        cache.save_prepared(pkey, prep)
    prep_s = time.time() - t_prep
    missing = [i for i in used if i not in lo_frames or i not in prep]
    if missing:
        raise Fail("bad_video", f"the video ended early (frame {missing[0]} of {n_src})", 3)

    # 5. Lip sync: UNet batches on the GPU while a second thread decodes the previous batch (Neural
    #    Engine), blends it into the source frames and streams them to ffmpeg
    emit("stage", stage="render", total=n)
    proc = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgr24", "-s", f"{a.size}x{a.size}",
         "-r", str(a.fps), "-i", "-", "-an", "-c:v", "libx264", "-crf", "18", "-pix_fmt", "yuv420p",
         "-movflags", "+faststart", a.out], stdin=subprocess.PIPE)
    jobs, err, written = queue.Queue(maxsize=3), [], [0]

    def writer():
        try:
            while True:
                job = jobs.get()
                if job is None:
                    return
                idx, z = job
                for j, fc in zip(idx, dec_faces(z)):
                    x1, y1, x2, y2 = prep[j][1]
                    fc = cv2.resize(fc, (x2 - x1, y2 - y1), interpolation=cv2.INTER_AREA)
                    img = get_image_blending(lo_frames[j], fc, prep[j][1], prep[j][2], prep[j][3])
                    proc.stdin.write(np.ascontiguousarray(img).tobytes())
                    written[0] += 1
                emit("progress", done=written[0], total=n)
        except BaseException as e:  # noqa: BLE001  surfaced in the main thread
            err.append(e)
            while jobs.get() is not None:  # unblock the producer
                pass

    t_render = time.time()
    th = threading.Thread(target=writer, daemon=True)
    th.start()
    t0 = torch.tensor([0], device=dev)
    lat_all = {i: torch.from_numpy(prep[i][0].astype(np.float32)).to(dev, dtype=dtype) for i in used}
    try:
        with torch.no_grad():
            for b0 in range(0, n, BATCH):
                if err:
                    break
                idx = order[b0:b0 + BATCH]
                lat = torch.stack([lat_all[j] for j in idx])
                aud = pe(chunks[b0:b0 + len(idx)].to(dev, dtype=dtype))
                pred = unet.model(lat, t0, encoder_hidden_states=aud).sample
                jobs.put((idx, (pred.float() / sf).cpu().numpy()))
        jobs.put(None)
        th.join()
        if err:
            raise err[0]
        proc.stdin.close()
        if proc.wait() != 0:
            raise Fail("ffmpeg", f"ffmpeg exited with {proc.returncode}")
    except BaseException:
        try:
            proc.kill()
        finally:
            if os.path.exists(a.out):
                os.remove(a.out)
        raise
    emit("info", load_s=round(t_prep - t_start, 1), prepare_s=round(prep_s, 1),
         render_s=round(time.time() - t_render, 1))
    emit("done", frames=written[0], out=a.out, seconds=round(time.time() - t_start, 1))
    return 0
