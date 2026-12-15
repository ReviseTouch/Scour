// Sahneleri gerçek sayfadan çeker: her durum bir PNG, yanında ne kadar ekranda kalacağı.
import { start, sleep } from './surucu.mjs';
import fs from 'fs';
const OUT = '/var/tmp/st/kare'; fs.rmSync(OUT, { recursive: true, force: true }); fs.mkdirSync(OUT, { recursive: true });
const o = await start({ dark: process.env.TEMA !== 'acik', scale: 2, w: 1280, h: 720 });
const T = []; let n = 0, scene = '', cap = '';
const snap = async (hold) => { const f = String(++n).padStart(3, '0') + '.png'; await o.shot(`${OUT}/${f}`); T.push({ f, hold, scene, cap }); };
const S = (s, c) => { scene = s; cap = c; };
const peek = async (on) => { const g = await o.at('#peek-grip'); if (!!(g && g[3] > 0) !== on) { await o.clickOn('#peek-toggle'); await sleep(400); } };
const focus = async () => { await o.click(600, 70); await sleep(150); };
const clear = async () => { await o.clickOn('#q-clear').catch(() => {}); await sleep(250); await focus(); };
const typed = async (s, hold = 110, settle = 350) => { for (const c of s) { await o.char(c); await sleep(settle); await snap(hold); } };

// Kurulu ikili eski simgeyi taşıyor; sayfadaki küçük işaret depodaki yeni simgeyle değiştirilir.
const LOGO = 'data:image/svg+xml;base64,' + fs.readFileSync('/home/hasan/Projeler/Scour/assets/scour.svg').toString('base64');
await o.ev(`document.querySelectorAll('img.logo').forEach(i => i.src = ${JSON.stringify(LOGO)})`);
// Hazırlık: boş sorgu, önizleme açık ve geniş, ipucu şeridi kapalı.
if (await o.at('#grep-close')) { await o.clickOn('#grep-close'); await sleep(300); }
await clear();
await o.ev(`[...document.querySelectorAll('button')].find(b=>b.textContent.trim()==='Not now')?.click()`);
await peek(true);
const g = await o.at('#peek-grip');
if (g && g[0] > 800) {
  await o.p.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: g[0], y: 400, button: 'left', clickCount: 1 });
  for (let x = g[0]; x >= 770; x -= 10) { await o.p.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: 400, button: 'left', buttons: 1 }); await sleep(20); }
  await o.p.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 770, y: 400, button: 'left', clickCount: 1 });
}
await peek(false);   // sahne kapalı panelle başlar
await clear(); await sleep(1200);

S('search', 'Every keystroke searches 911,008 files.');
await snap(1300);
await typed('harbour', 120);
T.at(-1).hold = 1500;

S('preview', 'Look without opening.');
await peek(true); await focus();
const tour = [['PDF', 2600], ['Excel', 2200], ['Photoshop', 2600], ['3D model', 2600], ['Video', 2600], ['Word', 2200], ['Markdown', 1800], ['Code', 1800], ['SVG', 1800], ['Photo', 1800], ['E-book', 2200], ['CSV', 1800], ['Zip', 2200]];
for (const [name, wait] of tour) { await o.key('ArrowDown'); await sleep(wait); cap = 'Look without opening.|' + name; await snap(620); }
T.at(-1).hold = 1100;

S('where', 'You decide what it indexes: disks, folders, what to skip.');
await peek(false);
await clear(); await sleep(400); await snap(450);
await o.clickOn('#qscope'); await sleep(1200); await snap(3400);
await o.key('Escape'); await sleep(400); await clear();

S('content', 'Search inside the files, not only their names.');
await snap(400);
await o.clickOn('#q-grep'); await sleep(500);
await o.ev(`(()=>{const e=document.querySelector('#grep-q'); e.focus(); e.select()})()`); await o.key('Backspace'); await sleep(300);
await snap(500);
for (const c of 'spring tide') { await o.char(c); await sleep(120); await snap(95); }
await sleep(5000); cap = 'Search inside the files, not only their names.|PDF · Word · Markdown · read where they lie'; await snap(3600);
await o.clickOn('#grep-close'); await sleep(500); await clear();

S('apps', 'It starts your apps, too.');
await clear(); await sleep(400); await snap(300);
await typed('a:fire', 130, 450);
T.at(-1).hold = 1500;

S('report', 'And it knows what fills the disk.');
await clear(); await sleep(300); await o.type('under:~', 40); await sleep(600);
await o.clickOn('#tab-report'); await sleep(6000); await snap(2600);
await o.clickOn('#tab-search'); await sleep(500); await clear();

fs.writeFileSync(`${OUT}/timeline.json`, JSON.stringify(T, null, 1));
console.log(n, 'kare,', T.reduce((a, b) => a + b.hold, 0) / 1000, 's');
await o.close(); process.exit(0);
