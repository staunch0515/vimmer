# Installs the Kokoro narration engine for Vimmer on Windows, as install_kokoro.sh does on macOS:
# a Python venv with kokoro-onnx and misaki, and the model files, in the same places under your
# user folder (where Vimmer looks for them). Everything stays local.
#
#   powershell -ExecutionPolicy Bypass -File rust-core\crates\vimmer-media\scripts\install_kokoro.ps1
#
# Needs Python 3.10–3.12 (python.org's installer, with the `py` launcher). Override the locations
# with VIMMER_KOKORO_VENV and VIMMER_KOKORO_MODELS, the interpreter with PYTHON.
$ErrorActionPreference = "Stop"

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Join-Path $env:USERPROFILE ".local\share\vimmer"
$venv = if ($env:VIMMER_KOKORO_VENV) { $env:VIMMER_KOKORO_VENV } else { Join-Path $root "kokoro-venv" }
$models = if ($env:VIMMER_KOKORO_MODELS) { $env:VIMMER_KOKORO_MODELS } else { Join-Path $root "models\kokoro" }
$python = Join-Path $venv "Scripts\python.exe"

Write-Host "venv:   $venv"
Write-Host "models: $models"

if (-not (Test-Path $python)) {
    if ($env:PYTHON) {
        & $env:PYTHON -m venv $venv
    } elseif (Get-Command py -ErrorAction SilentlyContinue) {
        # The python.org launcher: 3.12 when installed, else the newest 3.x.
        & py -3.12 -m venv $venv
        if ($LASTEXITCODE -ne 0) { & py -3 -m venv $venv }
    } else {
        & python -m venv $venv
    }
    if (-not (Test-Path $python)) { throw "Could not create the venv: install Python 3.12 from python.org and run this again." }
}
& $python -m pip install --upgrade pip
& $python -m pip install -r (Join-Path $here "requirements.txt")
if ($LASTEXITCODE -ne 0) { throw "pip could not install the Kokoro packages." }

New-Item -ItemType Directory -Force -Path $models | Out-Null
function Fetch($url, $file) {
    $dest = Join-Path $models $file
    if ((Test-Path $dest) -and ((Get-Item $dest).Length -gt 0)) {
        Write-Host "have $file"
        return
    }
    Write-Host "downloading $file"
    & curl.exe -fL --retry 3 -o "$dest.part" $url
    if ($LASTEXITCODE -ne 0) { throw "Could not download $file" }
    Move-Item -Force "$dest.part" $dest
}
$gh = "https://github.com/thewh1teagle/kokoro-onnx/releases/download"
Fetch "$gh/model-files-v1.0/kokoro-v1.0.onnx" "kokoro-v1.0.onnx"
Fetch "$gh/model-files-v1.0/voices-v1.0.bin" "voices-v1.0.bin"
Fetch "$gh/model-files-v1.1/kokoro-v1.1-zh.onnx" "kokoro-v1.1-zh.onnx"
Fetch "$gh/model-files-v1.1/voices-v1.1-zh.bin" "voices-v1.1-zh.bin"
Fetch "https://huggingface.co/hexgrad/Kokoro-82M-v1.1-zh/resolve/main/config.json" "config-v1.1-zh.json"

Write-Host "done. Vimmer finds Kokoro by itself (Preferences shows it)."
