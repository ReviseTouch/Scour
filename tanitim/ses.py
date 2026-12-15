#!/usr/bin/env python3
"""Tanıtım videosunun ses izi: tuş tıkları, liste adımları, fare tıkları, geçişler.

Hepsi burada üretilir (kayıt ya da hazır ses yok). Zamanlar cek.mjs'teki bekleme
sürelerinden hesaplanır; orada bir süre değişirse burada da değişmeli.

    python3 ses.py cikti.wav
"""
import sys
import wave
import math
import random
from array import array

SR = 48000
INTRO, PHONE, END = 4.4, 4.2, 3.4
rng = random.Random(7)

# ---- zaman çizelgesi (pencere sahnesinin başından, saniye) -----------------
keys, steps, clicks = [], [], []
t = 1.3                                  # boş sorgu
for _ in "harbour":
    keys.append(t); t += 0.12
t += 1.5 - 0.12
for i in range(13):                      # önizleme turu
    steps.append(t); t += 0.62
t += 1.1 - 0.62
where = t
t += 0.45; clicks.append(t); t += 3.4    # kapsam listesi açılır
content = t
t += 0.4; clicks.append(t); t += 0.5     # içerik kipi
for c in "spring tide":
    keys.append(t); t += 0.095
t += 3.6
apps = t
t += 0.3
for _ in "a:fire":
    keys.append(t); t += 0.13
t += 1.5 - 0.13
report = t
clicks.append(t); t += 2.6               # rapor sekmesi
APP = t
DUR = INTRO + APP + PHONE + END
out = [0.0] * (int(DUR * SR) + SR)


def put(sig, at, gain=1.0):
    i = int(at * SR)
    for k, v in enumerate(sig):
        out[i + k] += v * gain


def noise(n):
    return [rng.gauss(0, 1) for _ in range(n)]


def env(n, attack, decay):
    return [min(k / SR / attack, 1) * math.exp(-k / SR / decay) for k in range(n)]


def lowpass(x, hz):
    a = math.exp(-2 * math.pi * hz / SR); y = []; s = 0.0
    for v in x:
        s = (1 - a) * v + a * s; y.append(s)
    return y


def sine(f, n):
    w = 2 * math.pi * f / SR
    return [math.sin(w * k) for k in range(n)]


def mix(*parts):
    """(işaret, zarf, kazanç) üçlülerinin toplamı."""
    return [sum(s[k] * e[k] * g for s, e, g in parts) for k in range(len(parts[0][0]))]


def key():
    """Bir tuş: kısa, boğuk bir tık ve altında alçak bir vuruş."""
    n = int(0.07 * SR)
    return mix((lowpass(noise(n), 2600 + rng.uniform(-400, 400)), env(n, 0.0006, 0.007), 0.9),
               (sine(150 + rng.uniform(-18, 18), n), env(n, 0.001, 0.022), 0.55))


def step():
    """Listede bir satır aşağı: tuştan yumuşak, daha alçak."""
    n = int(0.09 * SR)
    return mix((sine(118 + rng.uniform(-6, 6), n), env(n, 0.0015, 0.03), 0.6),
               (lowpass(noise(n), 1500), env(n, 0.0008, 0.006), 0.5))


def click():
    """Fare tıkı: basış ve bırakış."""
    n = int(0.12 * SR); y = [0.0] * n; m = int(0.03 * SR)
    for at, g in ((0.0, 1.0), (0.055, 0.6)):
        i = int(at * SR); e = env(m, 0.0004, 0.004)
        for k, v in enumerate(lowpass(noise(m), 3800)):
            y[i + k] += v * e[k] * g
    return y


def swell(length, lo=220, hi=900):
    """Geçiş: süzülmüş gürültü, yükselip sönen."""
    n = int(length * SR); x = noise(n); a = lowpass(x, hi); b = lowpass(x, lo)
    return [(a[k] - b[k]) * math.sin(math.pi * k / n) ** 2 for k in range(n)]


def tone(freqs, length, decay):
    """Giriş ve kapanış kartı: iki üç saf sesin yumuşak çınlaması."""
    n = int(length * SR)
    return [sum(math.sin(2 * math.pi * f * k / SR) * g for f, g in freqs)
            * math.exp(-k / SR / decay) * min(k / SR / 0.012, 1) for k in range(n)]


# ---- yerleştirme ------------------------------------------------------------
put(tone([(293.66, 1.0), (440.0, 0.6), (587.33, 0.25)], 3.2, 0.9), 0.25, 0.16)     # logo
put(tone([(440.0, 0.8), (659.26, 0.4)], 2.2, 0.6), 1.5, 0.07)                      # bellek satırı
put(swell(0.9), INTRO - 0.7, 0.55)                                                # pencere gelir
for at in keys:
    put(key(), INTRO + at, 0.30 * rng.uniform(0.85, 1.1))
for at in steps:
    put(step(), INTRO + at, 0.26 * rng.uniform(0.9, 1.05))
for at in clicks:
    put(click(), INTRO + at, 0.22)
for at in (where, content, apps, report):                                         # sahne değişimi
    put(swell(0.45, 300, 1400), INTRO + at - 0.2, 0.16)
put(swell(1.1), INTRO + APP - 0.1, 0.5)                                            # telefon kayar
put(swell(0.8), INTRO + APP + PHONE - 0.25, 0.4)                                   # kapanış kartı
put(tone([(293.66, 1.0), (440.0, 0.6), (739.99, 0.3)], 3.2, 1.0), INTRO + APP + PHONE + 0.3, 0.16)

out = out[:int(DUR * SR)]
fade = int(0.4 * SR)
for k in range(fade):
    out[-fade + k] *= 1 - k / fade
peak = max(abs(v) for v in out)
scale = 10 ** (-6 / 20) / peak * 32767     # tepe -6 dBFS: arka planda kalır
pcm = array("h")
for v in out:
    s = int(v * scale); pcm.append(s); pcm.append(s)
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR)
    w.writeframes(pcm.tobytes())
print(f"süre {DUR:.3f} s · {len(keys)} tuş · {len(steps)} adım · {len(clicks)} tık")
