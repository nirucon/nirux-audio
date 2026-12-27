#!/usr/bin/env bash
# NIRUDAW 1.9.0: train a NAM model from a CAPTURE, on this computer.
#
#   nam-train.sh ~/Music/NIRUDAW/captures/<name> [model name]
#
# The capture folder holds input.wav, output.wav (48 kHz, lined up frame
# for frame by NIRUDAW) and capture.json. The model goes to
# ~/.local/share/nirux-audio/rack/user/<name>/<name>.nam, where NIRURACK
# and NIRUNAM find user models. TONE3000 has no training API, so this
# trains locally with the open source NAM trainer (neural-amp-modeler),
# in its own Python venv (CPU torch unless a GPU is there).
#
# Settings (environment):
#   NAM_EPOCHS   epochs (default 100; more is better and slower)
#   NAM_SIZE     standard (8 channels, default) or small (3 channels)
#   NAM_BATCHES  limit the batches per epoch (a quick test: 4)
#   NAM_VENV     the venv (default ~/.local/share/nirudaw/nam/venv)
set -euo pipefail
if [ $# -lt 1 ] || [ ! -f "$1/input.wav" ] || [ ! -f "$1/output.wav" ]; then
    echo "usage: nam-train.sh CAPTURE_FOLDER [NAME] (with input.wav and output.wav)" >&2
    exit 2
fi
cap=$(cd "$1" && pwd)
name=${2:-$(basename "$cap")}
data="${XDG_DATA_HOME:-$HOME/.local/share}"
venv=${NAM_VENV:-$data/nirudaw/nam/venv}
dest="$data/nirux-audio/rack/user/$name"
if [ ! -x "$venv/bin/python" ]; then
    echo "nam-train: making the venv in $venv (once; about 2 GB) ..."
    python3 -m venv "$venv"
    "$venv/bin/pip" install -q --upgrade pip
    if ! command -v nvidia-smi >/dev/null 2>&1; then
        "$venv/bin/pip" install -q torch --index-url https://download.pytorch.org/whl/cpu
    fi
    "$venv/bin/pip" install -q neural-amp-modeler
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/nam-train.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$dest"
NAM_CAP="$cap" NAM_WORK="$work" NAM_DEST="$dest" NAM_NAME="$name" "$venv/bin/python" -I - <<'PY'
import json, os, shutil, sys
from copy import deepcopy
from pathlib import Path
import torch
from nam.train import full
from nam.train import core

cap = Path(os.environ["NAM_CAP"])
work = Path(os.environ["NAM_WORK"])
dest = Path(os.environ["NAM_DEST"])
name = os.environ["NAM_NAME"]
epochs = int(os.environ.get("NAM_EPOCHS", "100"))
size = os.environ.get("NAM_SIZE", "standard")
batches = os.environ.get("NAM_BATCHES")
meta = {}
if (cap / "capture.json").exists():
    meta = json.loads((cap / "capture.json").read_text())
signal = meta.get("signal", "nirudaw")

# The pair is lined up already: delay 0.
common = {
    "x_path": str(cap / "input.wav"),
    "y_path": str(cap / "output.wav"),
    "delay": 0,
    "allow_unequal_lengths": False,
}
if signal == "nam-v3":
    v = core._V3_DATA_INFO
    train = {"ny": 8192, "start_samples": v.train_start, "stop_samples": v.validation_start}
    val = {"ny": None, "start_samples": v.validation_start}
else:
    # NIRUDAW's own signal: the last fifth validates.
    frames = int(meta.get("frames", 0)) or None
    if frames is None:
        import wave
        with wave.open(str(cap / "input.wav")) as w:
            frames = w.getnframes()
    cut = frames * 4 // 5
    train = {"ny": 8192, "stop_samples": cut}
    val = {"ny": None, "start_samples": cut, "require_input_pre_silence": None}
data_config = {
    "train": train,
    "validation": val,
    "common": common,
    "joint": [
        {"name": "nam.data.normalize_joint_dataset_output", "kwargs": {"level_rms_dbfs": -18.0}}
    ],
}
packed = core._get_packed_model_config()
sub = {"small": "channels_3", "standard": "channels_8"}.get(size, "channels_8")
one = next(s for s in packed["net"]["config"]["submodels"] if s["name"] == sub)
model_config = {
    "net": {"name": "WaveNet", "config": deepcopy(one["config"])},
    "loss": packed["loss"],
    "optimizer": packed["optimizer"],
    "lr_scheduler": packed["lr_scheduler"],
}
trainer = {"max_epochs": epochs}
if torch.cuda.is_available():
    trainer.update({"accelerator": "gpu", "devices": 1})
if batches:
    trainer["limit_train_batches"] = int(batches)
learning_config = {
    "train_dataloader": {"batch_size": 16, "shuffle": True, "pin_memory": False,
                         "drop_last": True, "num_workers": 0},
    "val_dataloader": {},
    "trainer": trainer,
}
full.main(data_config, model_config, learning_config, work, no_show=True, make_plots=False)
models = sorted(work.rglob("*.nam"))
if not models:
    sys.exit("nam-train: the trainer wrote no .nam")
out = dest / f"{name}.nam"
shutil.copyfile(models[-1], out)
# What it was made from, beside it.
(dest / "capture.json").write_text(json.dumps({**meta, "trained": {
    "epochs": epochs, "size": size, "batches_per_epoch": batches,
    "trainer": "neural-amp-modeler"}}, indent=2) + "\n")
print(f"nam-train: {out}")
PY
