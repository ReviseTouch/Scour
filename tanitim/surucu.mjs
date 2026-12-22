import { open, sleep } from './cdp.mjs';
import fs from 'fs';
export { sleep };
const KEYS = { Enter: 13, Tab: 9, Escape: 27, Backspace: 8, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, Delete: 46, F1: 112, F11: 122, ' ': 32, PageDown: 34, Home: 36, End: 35 };
export async function start({ w = 1280, h = 800, scale = 2, dark = false } = {}) {
  const p = await open(9377, 'about:blank');
  await p.send('Page.enable');
  await p.send('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: scale, mobile: false });
  if (dark) await p.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
  await p.send('Page.navigate', { url: fs.readFileSync('/var/tmp/st/url', 'utf8').trim() });
  await sleep(1500);
  await p.send('Page.startScreencast', { format: 'jpeg', quality: 10, everyNthFrame: 50 });
  await sleep(1500);
  const o = {
    p, ev: p.ev,
    async shot(file) { fs.writeFileSync(file, Buffer.from((await p.send('Page.captureScreenshot', { format: 'png' })).data, 'base64')); },
    async char(c) { await p.send('Input.dispatchKeyEvent', { type: 'keyDown', text: c, key: c, unmodifiedText: c }); await p.send('Input.dispatchKeyEvent', { type: 'keyUp', key: c }); },
    async type(s, d = 60) { for (const c of s) { await o.char(c); await sleep(d); } },
    async key(k, mod = 0) { // mod: 1 alt, 2 ctrl, 8 shift
      const base = { key: k, code: k.length === 1 ? 'Key' + k.toUpperCase() : k, windowsVirtualKeyCode: KEYS[k] ?? k.toUpperCase().charCodeAt(0), modifiers: mod };
      await p.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...base }); await p.send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    },
    async click(x, y) { for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) await p.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 }); },
    async move(x, y) { await p.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y }); },
    async at(sel) { return o.ev(`(()=>{const e=document.querySelector(${JSON.stringify(sel)}); if(!e) return null; const r=e.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2, r.width, r.height]})()`); },
    async clickOn(sel) { const r = await o.at(sel); if (!r) throw new Error('yok: ' + sel); await o.click(r[0], r[1]); return r; },
    close: p.close,
  };
  return o;
}
