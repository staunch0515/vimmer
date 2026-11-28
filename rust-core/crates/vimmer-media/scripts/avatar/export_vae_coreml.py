"""export_vae_coreml.py <site dir> <sd-vae dir> <out dir>: MuseTalk's sd-vae-ft-mse -> two CoreML
mlprograms (fp16) for 256x256 faces, so they run on the Neural Engine instead of the M1's slow MPS:
  vae_dec.mlpackage  latents 1x4x32x32 (already / scaling_factor) -> image 1x3x256x256 in -1..1
  vae_enc.mlpackage  image 1x3x256x256 in -1..1 -> latent mean 1x4x32x32 (before scaling_factor)
The encoder returns the mean instead of a random sample (steadier frames; the sample's noise is tiny).
Runs in ~1 min; no downloads."""
import os
import sys

import torch

SITE, VAE_DIR, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
sys.path.insert(0, SITE)
import coremltools as ct  # noqa: E402
from diffusers import AutoencoderKL  # noqa: E402

vae = AutoencoderKL.from_pretrained(VAE_DIR).eval()


class Dec(torch.nn.Module):
    def __init__(self, v):
        super().__init__()
        self.v = v

    def forward(self, z):
        return self.v.decoder(self.v.post_quant_conv(z))


class Enc(torch.nn.Module):
    def __init__(self, v):
        super().__init__()
        self.v = v

    def forward(self, x):
        return self.v.quant_conv(self.v.encoder(x))[:, :4]


os.makedirs(OUT, exist_ok=True)
for name, mod, shape, inp, out in (("vae_dec", Dec(vae), (1, 4, 32, 32), "z", "img"),
                                   ("vae_enc", Enc(vae), (1, 3, 256, 256), "x", "mean")):
    x = torch.randn(*shape) * 0.5
    with torch.no_grad():
        tr = torch.jit.trace(mod.eval(), x)
    ml = ct.convert(tr, inputs=[ct.TensorType(name=inp, shape=shape)], outputs=[ct.TensorType(name=out)],
                    convert_to="mlprogram", compute_precision=ct.precision.FLOAT16,
                    minimum_deployment_target=ct.target.macOS13)
    path = os.path.join(OUT, name + ".mlpackage")
    ml.save(path)
    print("saved", path, flush=True)
