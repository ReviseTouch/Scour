import { open, sleep } from './cdp.mjs';
import fs from 'fs';
import http from 'http';
import path from 'path';
const DIR = '/var/tmp/st/kare', OUT = '/var/tmp/st/film'; fs.rmSync(OUT, { recursive: true, force: true }); fs.mkdirSync(OUT);
const srv = http.createServer((q, r) => { const f = path.join(DIR, decodeURIComponent(q.url.split('?')[0])); fs.readFile(f, (e, d) => { if (e) { r.writeHead(404); r.end(); } else { r.writeHead(200, { 'content-type': f.endsWith('.svg') ? 'image/svg+xml' : f.endsWith('.html') ? 'text/html' : f.endsWith('.json') ? 'application/json' : 'image/png' }); r.end(d); } }); }).listen(7698, '127.0.0.1');
const p = await open(9377, 'about:blank');
await p.send('Page.enable');
await p.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
await p.send('Page.navigate', { url: 'http://127.0.0.1:7698/stage.html' }); await sleep(1500);
const dur = await p.ev('setup()'); const FPS = 30, N = Math.round(dur * FPS);
const only = process.argv[2] ? process.argv[2].split(',').map(Number) : null;
let prevKey = null, prevFile = null, shots = 0;
for (let n = 0; n < N; n++) {
  const t = n / FPS; if (only && !only.some(x => Math.abs(x - t) < 0.5 / FPS)) continue;
  const key = await p.ev(`seek(${t})`); const file = `${OUT}/${String(n).padStart(5, '0')}.jpg`;
  if (!only && key && key === prevKey) { fs.linkSync(prevFile, file); continue; }
  await p.ev('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))').catch(() => {});
  fs.writeFileSync(file, Buffer.from((await p.send('Page.captureScreenshot', { format: 'jpeg', quality: 94 })).data, 'base64')); shots++;
  prevKey = key; prevFile = file;
}
console.log('süre', dur.toFixed(1), 's ·', N, 'kare ·', shots, 'çekim');
await p.close(); srv.close(); process.exit(0);
