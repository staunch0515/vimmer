# Installs the Python environment for Vimmer's Claude features on Windows, as install_llm.sh does
# on macOS: a venv with the official anthropic SDK, where Vimmer looks for it. Nothing else is
# downloaded. The API key is not handled here: set ANTHROPIC_API_KEY in Windows' environment
# variables yourself (or run `setx ANTHROPIC_API_KEY ...`).
#
#   powershell -ExecutionPolicy Bypass -File rust-core\crates\vimmer-storyboard\scripts\install_llm.ps1
#
# Override the venv location with VIMMER_LLM_VENV, the interpreter with PYTHON.
$ErrorActionPreference = "Stop"

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$venv = if ($env:VIMMER_LLM_VENV) { $env:VIMMER_LLM_VENV } else { Join-Path $env:USERPROFILE ".local\share\vimmer\llm-venv" }
$python = Join-Path $venv "Scripts\python.exe"

Write-Host "venv: $venv"
if (-not (Test-Path $python)) {
    if ($env:PYTHON) {
        & $env:PYTHON -m venv $venv
    } elseif (Get-Command py -ErrorAction SilentlyContinue) {
        & py -3.12 -m venv $venv
        if ($LASTEXITCODE -ne 0) { & py -3 -m venv $venv }
    } else {
        & python -m venv $venv
    }
    if (-not (Test-Path $python)) { throw "Could not create the venv: install Python 3.12 from python.org and run this again." }
}
& $python -m pip install --upgrade pip
& $python -m pip install -r (Join-Path $here "requirements.txt")
if ($LASTEXITCODE -ne 0) { throw "pip could not install the anthropic SDK." }
& $python -c "import anthropic; print('anthropic', anthropic.__version__)"
Write-Host "done."
