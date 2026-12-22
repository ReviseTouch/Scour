#!/usr/bin/env python3
"""ev-kur.py'den sonra: vitrin dosyalarını "harbour" adıyla düzenler, tarihleri gerçekçi yapar."""
import os, random, shutil, subprocess, time
H = '/var/tmp/st/alex'; j = lambda *p: os.path.join(H, *p)
def mv(a, b):
    if os.path.exists(j(a)): os.makedirs(os.path.dirname(j(b)), exist_ok=True); os.rename(j(a), j(b))
mv('Documents/Reports/Annual Report 2026.pdf', 'Documents/Reports/Harbour Report 2026.pdf')
mv('Documents/Reports/Annual Report 2026.docx', 'Documents/Reports/Harbour Report 2026.docx')
mv('Documents/Reports/Budget 2027.xlsx', 'Documents/Reports/Harbour Budget 2027.xlsx')
mv('Desktop/Annual Report 2026.pdf', 'Desktop/Harbour Report 2026.pdf')
mv('Downloads/Annual Report 2026 (1).pdf', 'Downloads/Harbour Report 2026 (1).pdf')
mv('Pictures/poster-final.psd', 'Pictures/harbour-poster.psd'); mv('Desktop/poster-final.psd', 'Desktop/harbour-poster.psd')
mv('Projects/lighthouse/models/lamp-knot.stl', 'Projects/lighthouse/models/harbour-lamp.stl')
mv('Projects/lighthouse/models/lamp-knot.obj', 'Projects/lighthouse/models/harbour-lamp.obj')
mv('Videos/iceland-timelapse.mp4', 'Videos/harbour-timelapse.mp4')
mv('Documents/Notes/meeting-2026-12-08.md', 'Documents/Notes/harbour-notes.md')
mv('Projects/lighthouse/src/tide.rs', 'Projects/lighthouse/src/harbour.rs')
mv('Pictures/lighthouse-logo.svg', 'Pictures/harbour-logo.svg')
mv('Pictures/Iceland 2026/IMG_4120.jpg', 'Pictures/harbour-dawn.jpg')
mv('Documents/Books/The Time Machine - H. G. Wells.epub', 'Documents/Books/The Harbour at Night.epub')
mv('Downloads/lighthouse-0.4.2-src.zip', 'Downloads/harbour-src.zip')
mv('Projects/lighthouse/data/tides-2026.csv', 'Projects/lighthouse/data/harbour-tides.csv')
mv('Downloads/iceland-photos.tar.gz', 'Downloads/harbour-photos.tar.gz')
mv('Music/Northern Lines - Harbour/02 Harbour Lights.mp3', 'Music/Northern Lines - Tides/02 Harbour Lights.mp3')
for f in os.listdir(j('Music/Northern Lines - Harbour')) if os.path.isdir(j('Music/Northern Lines - Harbour')) else []:
    mv('Music/Northern Lines - Harbour/' + f, 'Music/Northern Lines - Tides/' + f)
if os.path.isdir(j('Music/Northern Lines - Harbour')): os.rmdir(j('Music/Northern Lines - Harbour'))
mv('Projects/lighthouse/data/harbours.json', 'Projects/lighthouse/data/ports.json')
mv('Documents/letter-harbour-master.eml', 'Documents/letter-to-sigrun.eml')
# 121 MB'lık kopyalar yerine 2-3 MB'lık tek dosyanın üç kopyası.
big = j('Downloads/iceland-timelapse-4k.mp4')
if os.path.getsize(big) > 20e6:
    subprocess.run(['ffmpeg', '-y', '-i', big, '-vf', 'hqdn3d=8:8:8:8', '-c:v', 'libx264', '-b:v', '2800k', '-pix_fmt', 'yuv420p', big + '.x.mp4'], check=True, capture_output=True)
    os.replace(big + '.x.mp4', big)
    shutil.copy(big, j('Videos/iceland-timelapse-4k.mp4')); shutil.copy(big, j('Desktop/timelapse (copy).mp4'))

random.seed(3); now = time.time(); D = 86400
rng = {'Documents/Reports': (2, 9), 'Documents/Invoices': (12, 330), 'Documents/Notes': (3, 40), 'Documents/Books': (200, 400), 'Documents': (4, 30),
       'Pictures/Iceland 2026': (88, 92), 'Pictures': (10, 60), 'Videos': (70, 90), 'Music': (120, 500), 'Projects': (5, 150), 'Downloads': (3, 25), 'Desktop': (2, 9)}
SHOW = ['Documents/Reports/Harbour Report 2026.pdf', 'Documents/Reports/Harbour Budget 2027.xlsx', 'Pictures/harbour-poster.psd',
        'Projects/lighthouse/models/harbour-lamp.stl', 'Videos/harbour-timelapse.mp4', 'Documents/Reports/Harbour Report 2026.docx',
        'Documents/Notes/harbour-notes.md', 'Projects/lighthouse/src/harbour.rs', 'Pictures/harbour-logo.svg', 'Pictures/harbour-dawn.jpg',
        'Documents/Books/The Harbour at Night.epub', 'Projects/lighthouse/data/harbour-tides.csv', 'Downloads/harbour-src.zip',
        'Downloads/harbour-photos.tar.gz', 'Music/Northern Lines - Tides/02 Harbour Lights.mp3',
        'Desktop/Harbour Report 2026.pdf', 'Downloads/Harbour Report 2026 (1).pdf', 'Desktop/harbour-poster.psd', 'Projects/lighthouse/models/harbour-lamp.obj']
show = {j(p): now - (0.9 + i * 0.37 + (i * i) * 0.11) * 3600 - 17 * i for i, p in enumerate(SHOW)}
for root, dirs, files in os.walk(H, topdown=False):
    rel = os.path.relpath(root, H)
    key = max((k for k in rng if rel == k or rel.startswith(k + '/')), key=len, default=None)
    a, b = rng.get(key, (300, 600)); ts = []
    for f in files:
        p = os.path.join(root, f)
        t = show.get(p) or now - random.uniform(a, b) * D
        os.utime(p, (t, t)); ts.append(t)
    ts += [os.stat(os.path.join(root, d)).st_mtime for d in dirs]
    t = (max(ts) if ts else now - 400 * D) - 26 * 3600   # klasörler vitrin dosyalarının önüne geçmesin
    os.utime(root, (t, t))
missing = [p for p in show if not os.path.exists(p)]
print('eksik:', missing)
