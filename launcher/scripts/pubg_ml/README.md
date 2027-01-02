# PUBG ML V3.1 offline verification

These tools read **existing local frames only**. They do not capture a live game,
open a game process, inject, hook, or download recordings. Production inference
remains Rust/tract-onnx; Python dependencies are only for offline measurement.
Use an already provisioned environment matching `requirements.txt`.

## Reproducible contract

* RGB uint8 source; pixel-centre bilinear sampling in canonical 320×180 space.
* Exact rational coordinates/weights, edge replication, **round nearest ties to
  even** to uint8, then float32 `byte / 127.5 - 1`. No epsilon fudge, float resize,
  or platform-dependent half-LSB decisions.
* Six ONNX inputs: frame, HUD montage, banner, centre, previous banner, previous
  centre. A missing first previous frame equals the current frame. Flat capture
  frames fail closed, do not update previous tensors/EMA/HUD history, but **do
  retain the original 333 ms capture clock** for cooldowns and evaluation.
* State/event EMA, health-history gate, raw confirmation, class cooldown, and
  class re-arm are mirrored in `gate.py`. V3 thresholds/cooldowns are unchanged;
  experimental re-arm changes were rejected after validation/holdout audit.
* Frozen evaluation: greedy 1:1 same-kind matching within ±3 original frames;
  headshot implies kill, but a same-frame headshot+kill counts once. Do not
  alter anchors/tolerance/splits to improve scores.

## Commands

Run from the repository root (`PYTHON` denotes the offline ML environment):

```sh
$PYTHON -m unittest discover -s launcher/scripts/pubg_ml -v
(cd launcher/src-tauri && cargo test --offline -j 2 pubg_events)
```

The cargo output prints the test binary path. Use that actual binary, not an
older cached executable. For faster offline replay only, optimize `pinion` **and** the inference
dependencies (`tract-linalg`, `tract-data`, `tract-core`, `tract-nnef`,
`tract-hir`, `tract-extra`, `tract-onnx-opl`, `tract-onnx`, `ndarray`) at
`profile.test.package.<name>.opt-level=2`. Optimizing only `pinion` leaves
unoptimized inference roughly an order of magnitude slower.
The ordinary required regression command is still run separately.

```sh
$PYTHON launcher/scripts/pubg_ml/cache.py \
  --model launcher/src-tauri/resources/pubg_vision_cnn.onnx \
  --frames /path/to/frames --out /path/to/new-cache VIDEO_ID...

$PYTHON launcher/scripts/pubg_ml/verify_stream.py \
  --binary /path/from/cargo/output \
  --model launcher/src-tauri/resources/pubg_vision_cnn.onnx \
  --frames /path/to/frames --cache /path/to/new-cache \
  --labels /path/to/labels --out /path/to/new-report VIDEO_ID...
```

Cache and report generation refuse to overwrite existing files. Each cache records model
and ordered source-frame SHA256s; verification rejects stale inputs, partial
streams, verdict mismatches, probability drift > .001, or unequal emissions.
The Rust probe identifies its embedded model SHA256; the verifier also records
the test executable SHA256 and rejects missing/mixed identities.
Exact input tensors (not merely sums or a few pixels) are SHA256-checked on
12 synthetic geometries in both Rust and Python, including 90°/180°/270°,
flips, odd dimensions, edge clipping and negative content origins.

Evidence, per-frame JSONL, caches, logs and measured reports live outside Git in
`/mnt/ssd120/evidence/fullmoon-pubg/pubg-ml-v3.1/`. The model and GT must remain
unchanged unless a separately train/validation-selected retraining is recorded.

## Input-byte and final holdout gates

```sh
$PYTHON launcher/scripts/pubg_ml/verify_preprocess.py \
  --binary /path/from/cargo/output --frames /path/to/frames \
  --out /path/to/new-input-parity.json --samples 64 \
  IIspzWGtonw EbKxv1FYYac MzmKrg4PMcw C1YyyJ0uHZ8

$PYTHON launcher/scripts/pubg_ml/summarize.py \
  --report /path/to/new-report/report.json --manifest /path/to/manifest_v3.json \
  --model launcher/src-tauri/resources/pubg_vision_cnn.onnx \
  --out /path/to/new-holdout-gate.json
```

The final gate requires every manifest holdout video exactly once, matching
model/binary identities, complete captures, runtime parity, **pooled gameplay
F1 >= 0.70**, historical Eb F1 >= 0.70, and exactly zero lobby event frames.
A failing result is written as evidence and exits nonzero; do not delete hard
videos, change GT, round up F1, or present parity alone as accuracy success.
An independent scalar `Fraction` oracle tests all eight rotation/flip mappings.
