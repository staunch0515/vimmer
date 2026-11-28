#!/bin/sh
# Adds the video-source narrator to an installed avatar engine (install_avatar.sh first):
# MuseTalk 1.5 lip sync, so a ~30 s clip of the person talking calmly can be the narrator. Only the
# mouth is redrawn; head, eyes and body stay real. Apple silicon, local, no paid service.
#
#   sh rust-core/crates/vimmer-media/scripts/avatar/install_lipsync.sh            # install
#   sh rust-core/crates/vimmer-media/scripts/avatar/install_lipsync.sh --dry-run  # only say what it would do
#
# Downloads (~4 GB), and only with VIMMER_AVATAR_ALLOW_DOWNLOAD=1:
#   - github.com/TMElyralab/MuseTalk at a pinned commit (MIT)
#   - huggingface.co/TMElyralab/MuseTalk musetalkV15/{unet.pth,musetalk.json} (MIT; trained on HDTF
#     + private data: the NOTICE asks to check commercial use of the weights with the HDTF owners)
#   - huggingface.co/stabilityai/sd-vae-ft-mse (MIT), huggingface.co/openai/whisper-tiny (Apache-2.0)
#   - face-parsing BiSeNet 79999_iter.pth (MIT, zllrunning/face-parsing.PyTorch) + torchvision resnet18
#   - PyPI diffusers==0.30.2 einops==0.8.1 into musetalk/site (the venv's transformers 4.39.2 is reused)
# MuseTalk's DWPose/S3FD face detection is not installed: MediaPipe (already there) replaces it.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
dest=${VIMMER_AVATAR_HOME:-$HOME/.local/share/vimmer/avatar}
allow=${VIMMER_AVATAR_ALLOW_DOWNLOAD:-0}
export PATH=/opt/homebrew/bin:/usr/local/bin:$PATH
COMMIT=2536eaf06b85f775d8e04b7fd81bf6699155a58d
HF=https://huggingface.co
PY="$dest/venv/bin/python"
M="$dest/musetalk"

[ -x "$PY" ] || { echo "the avatar engine is not installed in $dest: run install_avatar.sh first"; exit 1; }
command -v uv >/dev/null || { echo "uv is missing (brew install uv)"; exit 1; }
echo "install to: $M (~4 GB download)"
[ "${1:-}" = "--dry-run" ] && { echo "dry run: nothing changed"; exit 0; }
if [ "$allow" != 1 ]; then
    echo "Not downloading anything. Re-run with VIMMER_AVATAR_ALLOW_DOWNLOAD=1 to allow the downloads listed at the top of this script."
    exit 2
fi

mkdir -p "$M"
[ -d "$M/MuseTalk/.git" ] || git clone -q https://github.com/TMElyralab/MuseTalk.git "$M/MuseTalk"
git -C "$M/MuseTalk" checkout -q "$COMMIT"
cd "$M/MuseTalk"
mkdir -p models/musetalkV15 models/sd-vae models/whisper models/face-parse-bisent
dl() { [ -s "$2" ] || { curl -fL --retry 3 -C - -o "$2.part" "$1" && mv "$2.part" "$2"; }; echo "ok $2"; }
dl "$HF/TMElyralab/MuseTalk/resolve/main/musetalkV15/musetalk.json" models/musetalkV15/musetalk.json
dl "$HF/TMElyralab/MuseTalk/resolve/main/musetalkV15/unet.pth" models/musetalkV15/unet.pth
dl "$HF/stabilityai/sd-vae-ft-mse/resolve/main/config.json" models/sd-vae/config.json
dl "$HF/stabilityai/sd-vae-ft-mse/resolve/main/diffusion_pytorch_model.safetensors" models/sd-vae/diffusion_pytorch_model.safetensors
for f in config.json model.safetensors preprocessor_config.json; do
    dl "$HF/openai/whisper-tiny/resolve/main/$f" "models/whisper/$f"
done
dl https://download.pytorch.org/models/resnet18-f37072fd.pth models/face-parse-bisent/resnet18-f37072fd.pth
dl "https://drive.usercontent.google.com/download?id=154JgKpzCPW82qINcVieuPH3fZ2e0P812&export=download&confirm=t" \
    models/face-parse-bisent/79999_iter.pth

uv pip install --python "$PY" --target "$M/site" --no-deps \
    diffusers==0.30.2 einops==0.8.1 importlib_metadata==8.5.0 zipp==3.21.0
# the VAE on the Neural Engine (~3x faster than the M1's GPU; no download)
"$PY" "$here/export_vae_coreml.py" "$M/site" "$M/MuseTalk/models/sd-vae" "$M/coreml"
cp "$M/MuseTalk/LICENSE" "$dest/licenses/MuseTalk-LICENSE" 2>/dev/null || true
cp "$M/MuseTalk/NOTICE" "$dest/licenses/MuseTalk-NOTICE" 2>/dev/null || true
echo "done ($(du -sh "$M" | cut -f1)). Use a .mp4/.mov clip as the narrator photo."
