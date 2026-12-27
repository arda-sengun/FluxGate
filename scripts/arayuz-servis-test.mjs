// Gerçek arayüzü gerçek servisle dener: normal yetkiyle çalışır, servisi scripts/arayuz-yonetici.ps1 kurar.
// Kullanım: node scripts/arayuz-servis-test.mjs <mydpi-app.exe> <haberleşme klasörü> [kisa]
// Tam deneme motoru kısa sürede defalarca açıp kapatır. `kisa` yalnızca açılış, kapanış ve arkada
// çalışmayı dener, motoru üç kez açar.
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs'; import net from 'node:net'; import os from 'node:os'; import path from 'node:path';
const [, , exe, dir, only] = process.argv, sleep = ms => new Promise(r => setTimeout(r, ms)), PORT = 9333;
let failed = 0; const ok = (what, good, got = '') => { if (!good) failed++; console.log(`[${good ? 'GEÇTİ' : 'KALDI'}] ${what}${good ? '' : `: ${JSON.stringify(got)}`}`); return good; };
const flag = name => path.join(dir, name);
const ps = code => execFileSync('powershell.exe', ['-NoProfile', '-Command', `[Console]::OutputEncoding=[Text.Encoding]::UTF8; ${code}`], { encoding: 'utf8' }).trim();
const until = async (limit, f) => { const t = Date.now(); while (Date.now() - t < limit) { if (await f()) return ((Date.now() - t) / 1000).toFixed(1); await sleep(100); } return null; };
const driver = () => ps(`@(Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'").Count`) !== '0';
const site = (host, sec = 5) => { try { execFileSync('curl.exe', ['-s', '-o', 'NUL', '-m', `${sec}`, `https://${host}/`]); return true; } catch { return false; } };
const service = () => ps('(Get-Service MyDpi -ErrorAction SilentlyContinue).Status');

let app, ws, calls = new Map(), id = 0;
async function open() {
  app = spawn(exe, [], { stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } });
  let page; await until(15000, async () => { try { page = (await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()).find(t => t.type === 'page' && t.url.includes('tauri')); return !!page; } catch { return false; } });
  ws = new WebSocket(page.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
  ws.onmessage = e => { const m = JSON.parse(e.data); calls.get(m.id)?.(m); calls.delete(m.id); };
}
const run = async expression => (await new Promise(r => { calls.set(++id, r); ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } })); })).result.result?.value;
const title = () => run(`document.getElementById('title').textContent`), click = s => run(`document.querySelector(${JSON.stringify(s)}).click()`);
const shows = (want, limit = 10000) => until(limit, async () => (await title()) === want);
const type = (key, value) => run(`{ const i = document.getElementById('in-${key}'); i.value = ${JSON.stringify(value)}; i.form.requestSubmit(); }`);
// Arayüz, onun WebView2 süreçleri ve servisin toplam işlemci süresi ve belleği.
const usage = () => JSON.parse(ps(`$all=Get-CimInstance Win32_Process; $ids=@(${app.pid}); do { $n=$ids.Count; $ids=@($all | ? { $ids -contains $_.ProcessId -or $ids -contains $_.ParentProcessId } | % ProcessId) } while ($ids.Count -ne $n); $ui=$all | ? { $ids -contains $_.ProcessId }; $sv=$all | ? { $_.Name -eq 'mydpi-service.exe' }; $f={ param($l) $l=@($l | ? { $_ }); $c=0;$m=0; $l | % { $c+=($_.KernelModeTime+$_.UserModeTime)/10000; $m+=$_.PrivatePageCount/1MB }; @($c,[math]::Round($m),@($l).Count) }; ConvertTo-Json -Compress @{ ui=(& $f $ui); sv=(& $f $sv); at=[DateTimeOffset]::Now.ToUnixTimeMilliseconds() }`));
const measure = async (what, sec) => { const a = usage(); await sleep(sec * 1000); const b = usage(), dt = b.at - a.at, pc = k => (100 * (b[k][0] - a[k][0]) / dt).toFixed(1); console.log(`[ÖLÇÜM] ${what}: arayüz %${pc('ui')} çekirdek, ${b.ui[1]} MB (${b.ui[2]} süreç); servis %${pc('sv')}, ${b.sv[1]} MB (${b.sv[2]} süreç)`); };

const closeWindow = () => ps(`[void](Get-Process -Id ${app.pid}).CloseMainWindow()`), exited = () => until(8000, () => app.exitCode !== null);
const RUN = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run', bootEntry = () => { try { return execFileSync('reg.exe', ['query', RUN, '/v', 'MyDpi'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }); } catch { return null; } }, hadBoot = bootEntry() !== null;
const startMode = () => ps(`(Get-CimInstance Win32_Service -Filter "Name='MyDpi'").StartMode`);
const prefs = path.join(process.env.APPDATA, 'app.mydpi.desktop'), hadPrefs = fs.existsSync(prefs);
const game = path.join(os.tmpdir(), 'mydpi-oyun-denemesi.exe'); fs.copyFileSync(path.join(process.env.SystemRoot, 'System32/sort.exe'), game);
try {
  ok('servis kuruldu', await until(90000, () => fs.existsSync(flag('kuruldu'))));
  ok('kurulunca kendiliğinden çalışmıyor', service() === 'Stopped', service());
  ok('kapalıyken discord.com açılmıyor', !site('discord.com'));
  await open();
  ok('arayüz servisi başlattı ve bağlandı', await shows('Kapalı'), await title());
  ok('motor istenmeden açılmadı', !driver());

  // ---- yetki
  const token = ps(`Add-Type -Name T -Namespace W -MemberDefinition '[DllImport("advapi32.dll")] public static extern bool OpenProcessToken(IntPtr p, uint a, out IntPtr t); [DllImport("advapi32.dll")] public static extern bool GetTokenInformation(IntPtr t, int c, out int v, int l, out int r);'; $t=[IntPtr]::Zero; $v=9; $r=0; [void][W.T]::OpenProcessToken((Get-Process -Id ${app.pid}).Handle, 8, [ref]$t); [void][W.T]::GetTokenInformation($t, 20, [ref]$v, 4, [ref]$r); $v`);
  ok('arayüz yönetici değil', token === '0', token);
  const refused = code => ps(`try { ${code}; 'oldu' } catch { 'red' }`);
  ok('yetkisiz kullanıcı servisi durduramaz', refused('Stop-Service MyDpi -ErrorAction Stop') === 'red');
  ok('yetkisiz kullanıcı ayar dosyasını yazamaz', refused(`[IO.File]::WriteAllText("$env:ProgramFiles\\MyDpi\\config.json", '{}')`) === 'red');
  ok('yetkisiz program servisin kanalını taklit edemez', refused(`$p=New-Object IO.Pipes.NamedPipeServerStream('MyDpi','InOut',16); $p.Dispose()`) === 'red');
  const raw = text => new Promise(r => { const c = net.connect('\\\\.\\pipe\\MyDpi'); let got = ''; c.on('data', d => { got += d; if (got.endsWith('\n')) c.destroy(); }); c.on('error', () => {}); c.on('close', () => r(got)); c.write(text); setTimeout(() => c.destroy(), 3000); });
  const pid = ps(`(Get-CimInstance Win32_Service -Filter "Name='MyDpi'").ProcessId`);
  for (const bad of ['\n', '{"cmd":"run","path":"calc.exe"}\n', '\u0000\u0001{{{\n', 'x'.repeat(600000) + '\n']) { const got = await raw(bad); ok(`bozuk istek yanıtsız: ${JSON.stringify(bad.slice(0, 20))}`, got === '', got); }
  const wrong = await raw('{"cmd":"configure","config":{"hosts":["com"],"method":"kayit-basligi"}}\n'); ok('geçersiz ayar reddedilir', wrong.startsWith('{"Err"'), wrong);
  ok('servis bozuk isteklerden sonra aynı süreç', pid === ps(`(Get-CimInstance Win32_Service -Filter "Name='MyDpi'").ProcessId`));

  // ---- aç, istisna, çökme
  let t, page;
  await click('#power'); t = await shows('Açık'); ok(`düğmeyle açıldı (${t} sn)`, t, await title());
  t = await until(12000, () => site('discord.com', 4)); ok(`discord.com açıldı (${t} sn)`, t);
  if (only === 'kisa') { await click('#go-prefs'); await click('#tray'); await sleep(500); await click('#back'); } else {
  await click('#go-sites'); await type('exceptions', 'discord.com'); await sleep(300); ok('istisna eklenince motor yenilendi', await shows('Açık'));
  await sleep(500); ok('istisnadaki discord.com artık açılmıyor', !site('discord.com'));
  await click('[data-act=dropExcept]'); await sleep(300); await shows('Açık'); t = await until(12000, () => site('discord.com', 4)); ok(`istisna silinince yine açıldı (${t} sn)`, t); await click('#back');
  fs.writeFileSync(flag('cokert-engine'), ''); t = await until(5000, async () => (await title()) !== 'Açık'); ok('motor çökünce pencere fark etti', t);
  t = await shows('Açık'); ok(`motor kendiliğinden geri geldi (${t} sn)`, t); ok('discord.com yine açık', await until(12000, () => site('discord.com', 4)));
  fs.writeFileSync(flag('oldur-service'), ''); await until(5000, () => !fs.existsSync(flag('oldur-service'))); await sleep(1000);
  t = await shows('Açık', 20000); ok(`gözetmen çökünce arayüz yeniden bağlandı, durum yine açık (${t} sn)`, t && service() === 'Running', await title()); ok('discord.com yine açık', await until(12000, () => site('discord.com', 4)));

  // ---- başka bir program motoru kapatır
  fs.writeFileSync(flag('kapat-engine'), ''); t = await shows('Durduruldu'); ok(`dışarıdan kapatılınca pencere söyledi (${t} sn)`, t, await title());
  await sleep(4000); ok('kendiliğinden yeniden açılmadı, sürücü yok', (await title()) === 'Durduruldu' && !driver());
  await click('#power'); t = await shows('Açık'); ok(`yeniden dene ile açıldı (${t} sn)`, t); ok('discord.com yine açık', await until(12000, () => site('discord.com', 4)));

  // ---- arayüz çökmesi
  app.kill('SIGKILL'); await sleep(1500);
  ok('arayüz çökünce motor çalışmayı sürdürdü', driver() && site('discord.com'));
  await open(); ok('yeniden açılan arayüz durumu doğru gösterdi', await shows('Açık'), await title());

  // ---- uygulama kuralı
  await click('#go-rules'); await type('rules', path.basename(game)); await sleep(300); await shows('Açık');
  await run(`{ const s = document.getElementById('rule-0'); s.value = 'kapat'; s.dispatchEvent(new Event('change', { bubbles: true })); }`); await sleep(300); await shows('Açık'); await click('#back');
  let play = spawn(game, [], { stdio: ['pipe', 'ignore', 'ignore'] }); t = await shows('Duraklatıldı'); ok(`kuraldaki program açılınca durakladı (${t} sn), sürücü yok`, t && !driver());
  ok('programın adı yazıyor', (await run(`document.getElementById('more').textContent`)).startsWith(path.basename(game)));
  play.kill(); t = await shows('Açık'); ok(`program kapanınca geri açıldı (${t} sn)`, t);

  // ---- yöntem arama
  const hint = () => run(`document.querySelector('#slot .hint').textContent`), tuning = () => run(`document.getElementById('tune').disabled`);
  await click('#go-tune'); await click('#tune'); await until(20000, async () => (await hint()).includes('/ 12'));
  play = spawn(game, [], { stdio: ['pipe', 'ignore', 'ignore'] }); t = await until(8000, async () => !(await tuning())); ok(`arama sürerken program açılınca arama bırakıldı (${t} sn)`, t && !driver(), await hint());
  play.kill(); await shows('Açık'); await click('#tune'); await sleep(500); t = await until(150000, async () => !(await tuning())); ok(`yöntem arama bitti (${t} sn): ${await hint()}`, t && (await hint()).includes('seçildi'), await hint());
  await click('#back'); await shows('Açık'); ok('aramadan sonra discord.com açık', await until(12000, () => site('discord.com', 4)));

  // ---- işlemci
  await sleep(8000); await measure('pencere açık, motor çalışıyor', 10);
  closeWindow(); ok('pencere kapanınca arayüz süreci bitti', await exited()); await sleep(2000);
  ok('motor arkada çalışmayı sürdürdü', driver() && site('discord.com')); await measure('arkada, pencere ve simge yok', 10);
  await sleep(22000); ok('arayüzsüz 30 sn sonra da çalışıyor', service() === 'Running' && driver() && site('discord.com'));
  await open(); ok('yeniden açılınca durumu gösterdi', await shows('Açık'), await title());
  await click('#go-prefs'); await click('#tray'); await sleep(700); closeWindow(); await sleep(3000);
  ok('simge istenince süreç kaldı', app.exitCode === null); await measure('arkada, simge var', 10);
  const second = spawn(exe, [], { stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } });
  ok('ikinci kez açılınca yenisi kapandı', await until(8000, () => second.exitCode !== null)); second.kill();
  ok('var olan pencereyi geri getirdi', await until(10000, async () => { try { page = (await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()).find(p => p.type === 'page' && p.url.includes('tauri')); return !!page; } catch { return false; } }));
  ws = new WebSocket(page.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r); ws.onmessage = e => { const m = JSON.parse(e.data); calls.get(m.id)?.(m); calls.delete(m.id); }; await sleep(500);
  }

  // ---- kapanış
  await click('#power'); t = await shows('Kapalı'); ok(`düğmeyle kapandı (${t} sn), sürücü yok`, t && !driver()); ok('kapalıyken discord.com yine açılmıyor', !site('discord.com'));
  await click('#go-prefs'); await click('#tray');
  ok('simge kapatılınca oturum açılışı kaydı silindi', bootEntry() === null, bootEntry());
  ok('servis Windows ile başlayacak', startMode() === 'Auto', startMode()); await click('#boot'); await sleep(700); ok('"Windows ile başlat" kapatılınca başlamayacak', startMode() === 'Manual', startMode());
  await click('#boot'); await sleep(700); ok('açılınca yine başlayacak', startMode() === 'Auto', startMode());
  closeWindow(); ok('simge kapatılınca süreç yine bitti', await exited());
  if (!hadBoot) { app = spawn(exe, ['--acilista'], { stdio: 'ignore' }); ok('simge istenmiyorsa oturum açılışındaki süreç hemen bitti', await exited()); }
  // Bilgisayarın yeniden açılması yerine: açık bırakılan servis arayüzsüz yeniden başlatılır.
  await open(); await click('#power'); await shows('Açık'); closeWindow(); await exited(); fs.writeFileSync(flag('yeniden-baslat'), '');
  ok('servis yeniden başladı', await until(30000, () => !fs.existsSync(flag('yeniden-baslat')))); ok('açık bırakılan motor arayüzsüz açıldı', await until(8000, driver)); ok('discord.com açık', await until(12000, () => site('discord.com', 4)));
  await open(); await shows('Açık'); await click('#power'); await shows('Kapalı'); closeWindow(); await exited(); ok('kapatınca sürücü kalktı', !driver());
  t = await until(35000, () => service() === 'Stopped'); ok(`arayüz yokken servis de kapandı (${t} sn)`, t);
  ok('kapandıktan sonra internet normal', site('example.com', 8));
} catch (e) { ok('beklenmeyen hata', false, `${e.stack}`); }
finally {
  app?.kill(); fs.writeFileSync(flag('bitti'), '');
  ok('kaldırma', await until(40000, () => fs.existsSync(flag('kaldirildi'))) && fs.readFileSync(flag('kaldirildi'), 'utf8') === 'BAŞARILI', fs.existsSync(flag('kaldirildi')) && fs.readFileSync(flag('kaldirildi'), 'utf8'));
  fs.rmSync(game, { force: true, maxRetries: 5, retryDelay: 200 }); if (!hadBoot && bootEntry() !== null) execFileSync('reg.exe', ['delete', RUN, '/v', 'MyDpi', '/f'], { stdio: 'ignore' });
  if (!hadPrefs) fs.rmSync(prefs, { recursive: true, force: true });
}
console.log(`SONUÇ: ${failed ? `${failed} KALDI` : 'BAŞARILI'}`); process.exit(failed ? 1 : 0);
