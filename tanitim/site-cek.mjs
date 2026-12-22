// Sitenin ekran görüntüleri: gerçek sayfadan dört durum. Kullanım: node site-cek.mjs <çıktı dizini>
import { start, sleep } from './surucu.mjs';
import fs from 'fs';
const OUT = process.argv[2]; fs.mkdirSync(OUT, { recursive: true });
const o = await start({ dark: true, scale: 2, w: 1280, h: 760 });
const LOGO = 'data:image/svg+xml;base64,' + fs.readFileSync('/home/hasan/Projeler/Scour/assets/scour.svg').toString('base64');
await o.ev(`document.querySelectorAll('img.logo').forEach(i => i.src = ${JSON.stringify(LOGO)})`);
const peek = async (on) => { const g = await o.at('#peek-grip'); if (!!(g && g[3] > 0) !== on) { await o.clickOn('#peek-toggle'); await sleep(400); } };
const focus = async () => { await o.click(600, 70); await sleep(150); };
const clear = async () => { await o.clickOn('#q-clear').catch(() => {}); await sleep(250); await focus(); };
if (await o.at('#grep-close')) { await o.clickOn('#grep-close'); await sleep(300); }
await clear();
await o.ev(`[...document.querySelectorAll('button')].find(b=>/^(Not now|Şimdi değil)$/.test(b.textContent.trim()))?.click()`);
await peek(true);
const g = await o.at('#peek-grip');
if (g && g[0] > 800) {
  await o.p.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: g[0], y: 400, button: 'left', clickCount: 1 });
  for (let x = g[0]; x >= 770; x -= 10) { await o.p.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: 400, button: 'left', buttons: 1 }); await sleep(20); }
  await o.p.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 770, y: 400, button: 'left', clickCount: 1 });
}
// 1. arama, önizleme kapalı (yüzler bölümü)
await peek(false); await clear(); await o.type('harbour', 60); await sleep(1500); await o.shot(`${OUT}/web.png`);
// 2. önizleme: PDF seçili
await peek(true); await focus(); await o.key('ArrowDown'); await sleep(3500); await o.shot(`${OUT}/preview.png`);
// 3. içerik araması
await peek(false); await clear(); await sleep(300);
await o.clickOn('#q-grep'); await sleep(500);
await o.ev(`(()=>{const e=document.querySelector('#grep-q'); e.focus(); e.select()})()`); await o.key('Backspace'); await sleep(300);
await o.type('spring tide', 80); await sleep(7000); await o.shot(`${OUT}/content.png`);
await o.clickOn('#grep-close'); await sleep(500);
// 4. rapor
await clear(); await sleep(300); await o.type('under:~', 40); await sleep(600);
await o.clickOn('#tab-report'); await sleep(7000); await o.shot(`${OUT}/report.png`);
await o.clickOn('#tab-search'); await sleep(500); await clear();
await o.close(); process.exit(0);
