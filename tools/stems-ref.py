#!/usr/bin/env python3
# STEM SPLIT (1.21): TensorFlow's output of one of Spleeter's U-Nets, for
# checking NIRUDAW's own implementation (crates/nirudaw/src/stems). A
# developer's tool only: NIRUDAW needs neither Python nor TensorFlow.
#
#   python3 -m venv venv && venv/bin/pip install tensorflow-cpu "numpy<2.2"
#   venv/bin/python -I tools/stems-ref.py MODEL_DIR/model NET OUT_DIR elu
#
# MODEL_DIR is an installed model (`nirudaw stems install 4`, then
# ~/.local/share/nirudaw/models/spleeter-4stems; the checkpoint prefix is
# "model"). NET is the source (0 vocals, 1 drums or piano, ...). It writes
# OUT_DIR/input.f32 and OUT_DIR/logits.f32 (64 frames, 1024 bins, 2
# channels); NIRUDAW_STEMS_REF=DIR (with ref4/ for 4 stems net 0 and ref5/
# for 5 stems net 1) makes `cargo test stems` compare against them.
import sys, numpy as np, tensorflow as tf
from tensorflow.keras import layers as L
ck, j, out, elu_kind = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
r = tf.train.load_checkpoint(ck)
def nm(b, n): return b if n == 0 else f"{b}_{n}"
act = (lambda: L.ELU()) if elu_kind == "elu" else (lambda: L.LeakyReLU(0.2))
T, F = 64, 1024
inp = tf.keras.Input((T, F, 2))
convs, bns, cts = [], [], []
def conv(f, x):
    c = L.Conv2D(f, (5,5), strides=(2,2), padding="same"); convs.append(c); return c(x)
def bn(x):
    b = L.BatchNormalization(axis=-1); bns.append(b); return b(x)
def ct(f, x):
    c = L.Conv2DTranspose(f, (5,5), strides=(2,2), padding="same"); cts.append(c); return c(x)
fl = [16,32,64,128,256,512]
c1 = conv(fl[0], inp); r1 = act()(bn(c1))
c2 = conv(fl[1], r1); r2 = act()(bn(c2))
c3 = conv(fl[2], r2); r3 = act()(bn(c3))
c4 = conv(fl[3], r3); r4 = act()(bn(c4))
c5 = conv(fl[4], r4); r5 = act()(bn(c5))
c6 = conv(fl[5], r5); _ = act()(bn(c6))
u = bn(act()(ct(fl[4], c6))); m = L.Concatenate(axis=-1)([c5, u])
u = bn(act()(ct(fl[3], m))); m = L.Concatenate(axis=-1)([c4, u])
u = bn(act()(ct(fl[2], m))); m = L.Concatenate(axis=-1)([c3, u])
u = bn(act()(ct(fl[1], m))); m = L.Concatenate(axis=-1)([c2, u])
u = bn(act()(ct(fl[0], m))); m = L.Concatenate(axis=-1)([c1, u])
u = bn(act()(ct(1, m)))
last = L.Conv2D(2, (4,4), dilation_rate=(2,2), padding="same"); convs.append(last)
y = last(u)
model = tf.keras.Model(inp, y)
for i, c in enumerate(convs):
    n = nm("conv2d", 7*j+i); c.set_weights([r.get_tensor(n+"/kernel"), r.get_tensor(n+"/bias")])
for i, c in enumerate(cts):
    n = nm("conv2d_transpose", 6*j+i); c.set_weights([r.get_tensor(n+"/kernel"), r.get_tensor(n+"/bias")])
for i, b in enumerate(bns):
    n = nm("batch_normalization", 12*j+i)
    b.set_weights([r.get_tensor(n+"/gamma"), r.get_tensor(n+"/beta"), r.get_tensor(n+"/moving_mean"), r.get_tensor(n+"/moving_variance")])
rng = np.random.default_rng(7)
x = (np.abs(rng.standard_normal((1,T,F,2))) * np.exp(-np.arange(F)/200.0)[None,None,:,None] * 3.0).astype(np.float32)
logits = model(x, training=False).numpy().astype(np.float32)
x.tofile(out + "/input.f32"); logits.tofile(out + "/logits.f32")
print("eps", bns[0].epsilon, "logits", logits.shape, float(np.abs(logits).mean()))
