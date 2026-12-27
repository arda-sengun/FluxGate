// Arayüz sayfasını penceresiz Chrome'da sahte bir servisle dener. Motor, sürücü ve ağ gerekmez.
// Kullanım: node scripts/arayuz-test.mjs [ekran görüntüsü klasörü]
import { spawn } from 'node:child_process';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
const shots = process.argv[2], root = path.dirname(path.dirname(fileURLToPath(import.meta.url))), sleep = ms => new Promise(r => setTimeout(r, ms));
const chrome = [process.env.CHROME, 'C:/Program Files/Google/Chrome/Application/chrome.exe', 'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe'].find(p => p && fs.existsSync(p));
let failed = 0; const ok = (what, good, got) => { if (!good) failed++; console.log(`[${good ? 'GEÇTİ' : 'KALDI'}] ${what}${good ? '' : `: ${JSON.stringify(got)}`}`); };

// ---- metinler: iki dilde aynı anahtarlar, servisin bütün yöntemleri
const TEXT = new Function(fs.readFileSync(path.join(root, 'app/ui/text.js'), 'utf8') + ';return TEXT')();
const keys = o => Object.entries(o).flatMap(([k, v]) => typeof v === 'object' ? Object.keys(v).map(x => `${k}.${x}`) : `${k}:${typeof v}`).sort().join();
ok('iki dilde aynı yazılar var', keys(TEXT.tr) === keys(TEXT.en));
const methods = [...fs.readFileSync(path.join(root, 'crates/engine/src/tune.rs'), 'utf8').matchAll(/^    \("([a-z-]+)", Strategy/gm)].map(m => m[1]);
ok(`${methods.length} yöntemin de adı var`, methods.length > 5 && methods.every(m => TEXT.tr.methods[m]), methods);

// ---- sahte servis: sayfanın içinde çalışır
const fake = () => {
  const calls = window.calls = []; let listener = () => {};
  const view = window.view = {
    state: { seq: 1, power: 'off', since: null, app: null, error: null, tune: 'never', config: { mode: 'tum-siteler', hosts: ['discord.com', 'discord.gg'], exceptions: [], method: 'kayit-basligi', rules: [], boot: true } },
    problem: null, prefs: { theme: 'light', lang: 'system', tray: true }, turkish: true,
    packs: [{ id: 'discord', hosts: ['discord.com', 'discord.gg'] }, { id: 'roblox', hosts: ['roblox.com'] }],
  };
  window.push = change => { change?.(view); listener({ payload: structuredClone(view) }); };
  window.__TAURI__ = {
    core: { invoke: async (name, args) => {
      calls.push([name, structuredClone(args)]);
      if (name === 'look') return structuredClone(view);
      await new Promise(r => setTimeout(r, window.slow ?? 0));
      if (window.refuse) throw 'olmaz';
      if (name === 'configure') view.state.config = args.config;
      if (name === 'set_prefs') { view.prefs = args.prefs; view.turkish = args.prefs.lang !== 'en'; }
      if (name === 'power') view.state.power = args.on ? 'starting' : 'stopping';
      view.state.seq++; window.push();
      if (name !== 'set_prefs') return structuredClone(view.state);
    } },
    event: { listen: async (_, f) => { listener = f; } },
  };
};

const prof = fs.mkdtempSync(path.join(os.tmpdir(), 'mydpi-arayuz-'));
const proc = spawn(chrome, ['--headless=new', '--no-first-run', '--disable-extensions', '--allow-file-access-from-files', '--remote-debugging-port=0', '--window-size=420,700', `--user-data-dir=${prof}`, 'about:blank'], { stdio: 'ignore' });
try {
  let port; for (let i = 0; i < 80 && !port; i++) { await sleep(100); try { port = fs.readFileSync(path.join(prof, 'DevToolsActivePort'), 'utf8').split('\n')[0]; } catch {} }
  const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === 'page');
  const ws = new WebSocket(page.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
  let id = 0; const waiting = new Map(), errors = [];
  ws.onmessage = e => {
    const m = JSON.parse(e.data);
    if (m.method === 'Runtime.exceptionThrown') errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    waiting.get(m.id)?.(m); waiting.delete(m.id);
  };
  const call = (method, params = {}) => new Promise(r => { waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  const run = async expression => { const r = (await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })).result; if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description); return r.result.value; };
  const shot = async name => { if (shots) { await sleep(700); fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from((await call('Page.captureScreenshot')).result.data, 'base64')); } };
  await call('Runtime.enable'); await call('Page.enable');
  await call('Emulation.setDeviceMetricsOverride', { width: 420, height: 700, deviceScaleFactor: 1, mobile: false });
  await call('Page.addScriptToEvaluateOnNewDocument', { source: `(${fake})()` });
  await call('Page.navigate', { url: 'file:///' + encodeURI(path.join(root, 'app/ui/index.html').replace(/\\/g, '/')) }); await sleep(600);

  const t = s => run(`document.querySelector(${JSON.stringify(s)})?.textContent ?? null`), click = s => run(`document.querySelector(${JSON.stringify(s)}).click(); new Promise(r => setTimeout(r, 30))`);
  const push = change => run(`push(v => { ${change} }); 1`), last = () => run('calls.at(-1)');
  const type = async (key, value) => { await run(`{ const i = document.getElementById('in-${key}'); i.value = ${JSON.stringify(value)}; i.form.requestSubmit(); } new Promise(r => setTimeout(r, 30))`); };
  const is = async (what, got, want) => ok(what, JSON.stringify(got) === JSON.stringify(want), got);

  await is('kapalı', await t('#title'), 'Kapalı'); await shot('kapali');
  await click('#power'); await is('düğme "aç" ister', await last(), ['power', { on: true }]);
  await is('açılıyor', await t('#title'), 'Açılıyor');
  await click('#power'); await is('açılırken vazgeçilebilir', await last(), ['power', { on: false }]);
  await is('kapanırken düğme beklemede', await run(`document.getElementById('power').disabled`), true);
  await push(`v.state.power = 'on'; v.state.since = Date.now() - 125 * 60000`);
  await is('açık kalma süresi', await t('#since'), '2 saat 5 dakikadır açık'); await shot('acik');
  await push(`v.state.power = 'paused'; v.state.since = null; v.state.app = 'oyun.exe'`);
  ok('duraklatan uygulama yazıyor', (await t('#more')).startsWith('oyun.exe açık'), await t('#more'));
  await click('#power'); await is('duraklatılmışken kapatılabilir', await last(), ['power', { on: false }]);
  await push(`v.state.power = 'error'; v.state.error = '<img src=x onerror=alert(1)>'`);
  await is('hata metni düz yazı', await run(`document.querySelectorAll('img').length`), 0); await shot('hata');
  await is('hatada düğme', await t('#power'), 'Yeniden dene');
  await click('#power'); await is('yeniden dener', await last(), ['power', { on: true }]);
  await push(`v.state.power = 'taken'; v.state.error = null`); await shot('kapatildi');
  await is('dışarıdan kapatılınca başlık', [await t('#title'), await t('#since'), await t('#power')], ['Durduruldu', '', 'Yeniden dene']);
  await click('#power'); await is('yeniden dene motoru ister', await last(), ['power', { on: true }]);

  await click('#go-sites');
  await type('exceptions', ' https://www.Örnek.com/a?b '); await is('adres temizlenir, Türkçe ad çevrilir', (await last())[1].config.exceptions, ['xn--rnek-4qa.com']);
  await type('exceptions', 'xn--rnek-4qa.com'); await is('aynı site', await t('#err-exceptions'), 'Bu site zaten listede.');
  for (const bad of ['', 'com', '1.2.3.4', '<img src=x>', 'a b.com', '-a.com']) { const n = await run('calls.length'); await type('exceptions', bad); ok(`site kabul edilmez: "${bad}"`, n === await run('calls.length') && (await t('#err-exceptions')).includes('ornek.com'), await last()); }
  await is('yazılan silinmez', await run(`document.getElementById('in-exceptions').value`), '-a.com');
  await click('[data-act=dropExcept]'); await is('istisna silinir', (await last())[1].config.exceptions, []);
  await click('#mode-yalnizca-listem'); await is('kapsam değişir', (await last())[1].config.mode, 'yalnizca-listem'); await shot('siteler');
  await is('paket durumu listeden', await run(`['discord', 'roblox'].map(p => document.getElementById('pack-' + p).ariaChecked)`), ['true', 'false']);
  await click('#pack-roblox'); await click('#pack-discord'); await is('paketler', (await last())[1].config.hosts, ['roblox.com']);
  await type('hosts', 'site.com.tr'); await is('kendi sitem', (await last())[1].config.hosts, ['roblox.com', 'site.com.tr']);
  await run('window.refuse = true'); await type('hosts', 'red.com'); await is('servis reddederse söylenir', await t('#err-hosts'), 'Kaydedilemedi: olmaz'); await run('window.refuse = false');
  await click('#back');

  await click('#go-rules');
  await type('rules', '"C:\\Oyunlar\\Şato\\a.exe"'); await is('eklenen uygulama muaf başlar', (await last())[1].config.rules, [{ app: 'C:\\Oyunlar\\Şato\\a.exe', action: 'dokunma' }]);
  for (const bad of ['a.txt', '<b>.exe', 'klasor\\a.exe', '.exe']) { const n = await run('calls.length'); await type('rules', bad); ok(`program kabul edilmez: "${bad}"`, n === await run('calls.length'), await last()); }
  await type('rules', 'b.exe'); await shot('uygulamalar');
  await run(`{ const s = document.getElementById('rule-1'); s.value = 'kapat'; s.dispatchEvent(new Event('change', { bubbles: true })); } new Promise(r => setTimeout(r, 30))`);
  await is('kural değişir', (await last())[1].config.rules[1], { app: 'b.exe', action: 'kapat' });
  await click('[data-act=dropRule]'); await is('kural silinir', (await last())[1].config.rules.map(r => r.app), ['b.exe']);
  await click('#back');

  await click('#go-tune'); await click('#tune'); await is('yöntem araması istenir', (await last())[0], 'tune');
  await push(`v.state.tune = { running: { step: 4, total: 12 } }`); ok('ilerleme', (await t('#slot .hint')).startsWith('5 / 12') && await run(`document.getElementById('tune').disabled`), await t('#slot .hint')); await shot('yontem');
  for (const r of ['never', 'found', 'nothing-to-split', 'no-internet', 'not-found', 'failed']) { await push(`v.state.tune = '${r}'`); ok(`arama sonucu: ${r}`, !['undefined', ''].includes(await t('#slot .hint')), await t('#slot .hint')); }
  await click('#back');
  // Ana ekran, motor aramada ya da yöntem bulunamamışken "her sitede çalışıyor" dememeli.
  await push(`v.state.power = 'on', v.state.tune = { running: { step: 0, total: 0 } }`); const more = await t('#more'); ok('ana ekran aramayı söyler', more.includes('aranıyor'), more); await shot('araniyor');
  await push(`v.state.tune = 'not-found'`); ok('ana ekran bulunamadığını söyler', (await t('#more')).includes('Hiçbir yöntem'), await t('#more'));
  await push(`v.state.tune = 'found'`); ok('ana ekran çalıştığını söyler', (await t('#more')).includes('çalışıyor'), await t('#more'));

  // Yanıt beklenmeden art arda yapılan değişiklikler birbirini ezmemeli.
  await run(`window.slow = 40; 1`); const clicks = (...ids) => run(`${JSON.stringify(ids)}.forEach(i => document.getElementById(i).click()); new Promise(r => setTimeout(r, 300))`);
  await click('#go-prefs'); await clicks('tray', 'boot', 'theme-dark'); await is('hızlı art arda ayar', await run('view.prefs'), { theme: 'dark', lang: 'system', tray: false }); await is('"Windows ile başlat" servise yazıldı', [await run('view.state.config.boot'), await run(`document.getElementById('boot').ariaChecked`)], [false, 'false']);
  await clicks('tray', 'boot', 'theme-light'); await click('#back'); await click('#go-sites');
  await run(`push(v => { v.state.config.mode = 'yalnizca-listem'; v.state.config.hosts = []; }); 1`); await clicks('pack-discord', 'pack-roblox'); await is('hızlı art arda paket', await run('view.state.config.hosts'), ['discord.com', 'discord.gg', 'roblox.com']);
  await run(`{ const i = document.getElementById('in-hosts'); i.value = 'cift.com'; i.form.requestSubmit(); i.form.requestSubmit(); } new Promise(r => setTimeout(r, 300))`); await is('çift basış tek kayıt', await run(`view.state.config.hosts.filter(h => h === 'cift.com').length`), 1);
  await run('window.slow = 0'); await click('#back');

  await click('#go-prefs'); await click('#lang-en'); await is('İngilizce', [await t('#slot h2'), await run('document.documentElement.lang')], ['Settings', 'en']);
  await click('#theme-dark'); await is('koyu tema', await run('document.documentElement.dataset.theme'), 'dark'); await shot('ayarlar');
  await click('#back'); await push(`v.state.power = 'on'; v.state.since = Date.now(); v.state.error = null`); await shot('acik-koyu');
  for (const p of ['connecting', 'not-installed', 'unreachable']) { await push(`v.kept ??= v.state; v.state = null; v.problem = '${p}'`); ok(`servis yokken: ${p}`, await run(`document.getElementById('power').disabled`) && !(await t('#more')).includes('undefined') && await t('#title') !== 'undefined', await t('#more')); }
  await shot('kurulu-degil'); await push(`v.state = v.kept; v.problem = null`);

  // Her bölüm, iki dil, iki tema, en küçük pencere: okunurluk ve taşma.
  const check = () => {
    const lum = c => { const [r, g, b] = c.match(/[\d.]+/g).slice(0, 3).map(v => { v /= 255; return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; }); return .2126 * r + .7152 * g + .0722 * b; }, bad = [];
    for (const el of document.querySelectorAll('p,button,h2,h3,label,span,small,select')) {
      if (!el.checkVisibility({ visibilityProperty: true }) || ![...el.childNodes].some(n => n.nodeType === 3 && n.textContent.trim()) || el.disabled) continue;
      let b = el; while (b && /, 0\)$|transparent/.test(getComputedStyle(b).backgroundColor)) b = b.parentElement;
      const [x, y] = [lum(getComputedStyle(el).color), lum(getComputedStyle(b ?? document.body).backgroundColor)], c = (Math.max(x, y) + .05) / (Math.min(x, y) + .05);
      if (c < 4.5) bad.push(`${el.textContent.trim().slice(0, 20)} ${c.toFixed(1)}`);
      if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).display !== 'inline') bad.push(`${el.textContent.trim().slice(0, 20)} taşıyor`);
    }
    if (document.documentElement.scrollWidth > innerWidth || document.querySelector('.home').scrollHeight > innerHeight + 1) bad.push('sayfa taşıyor');
    return bad;
  };
  await call('Emulation.setDeviceMetricsOverride', { width: 420, height: 560, deviceScaleFactor: 1, mobile: false });
  await push(`v.state.config.mode = 'yalnizca-listem'; v.state.config.rules = [{ app: 'C:\\\\Program Files\\\\Uzun Bir Klasor Adi\\\\oyun-baslatici.exe', action: 'kapat' }]`);
  for (const lang of ['tr', 'en']) for (const theme of ['light', 'dark']) {
    await push(`v.turkish = ${lang === 'tr'}; v.prefs.theme = '${theme}'`); await sleep(550);
    const bad = await run(`(${check})()`);
    for (const p of ['sites', 'rules', 'tune', 'prefs']) { await click(`#go-${p}`); await sleep(420); bad.push(...await run(`(${check})()`)); await click('#back'); await sleep(420); }
    await is(`okunur ve sığıyor: ${lang}, ${theme}`, bad, []);
  }
  await shot('en-kucuk');
  await is('sayfada hata yok', errors, []);
  await call('Browser.close');
} finally { await sleep(500); proc.kill(); fs.rmSync(prof, { recursive: true, force: true, maxRetries: 8, retryDelay: 300 }); }
console.log(`SONUÇ: ${failed ? `${failed} KALDI` : 'BAŞARILI'}`); process.exitCode = failed ? 1 : 0;
