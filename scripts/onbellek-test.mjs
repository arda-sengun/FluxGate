// MyDpi'dan önce açılmış uygulama sahte adresten kurtuluyor mu, açık indirmeler sürüyor mu?
// onbellek-test.ps1 başlatır. Boş profilli görünmez Chrome kullanır; kullanıcının Chrome'una dokunmaz.
import {spawn} from 'node:child_process'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [chrome,events]=process.argv.slice(2); const dir=fs.mkdtempSync(path.join(os.tmpdir(),'mydpi-cdp-'));
const sleep=ms=>new Promise(r=>setTimeout(r,ms)); const at=()=>new Date().toLocaleTimeString('tr-TR'); const log=(...a)=>console.log(at(),...a);
const c=spawn(chrome,['--headless=new','--no-first-run','--remote-debugging-port=0','--user-data-dir='+dir,'about:blank'],{stdio:'ignore'});
let port; for(let i=0;i<60&&!port;i++){await sleep(200);try{port=fs.readFileSync(path.join(dir,'DevToolsActivePort'),'utf8').split('\n')[0]}catch{}}
async function tab(){ const t=await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`,{method:'PUT'})).json(); const ws=new WebSocket(t.webSocketDebuggerUrl); await new Promise(r=>ws.onopen=r); let id=0; const w=new Map(); ws.onmessage=e=>{const m=JSON.parse(e.data); w.get(m.id)?.(m); w.delete(m.id)}; return (method,params={})=>new Promise(r=>{w.set(++id,r);ws.send(JSON.stringify({id,method,params}))}) }
const results={'hazırlık':[],'MyDpi açık':[],'yeniden açılış':[]};
const site=await tab(), down=await tab();
await down('Page.navigate',{url:'https://speed.cloudflare.com/cdn-cgi/trace'}); await sleep(2500);
// Yavaş okunan, uzun süren indirme.
await down('Runtime.evaluate',{expression:`window.s={n:0,d:'sürüyor'};(async()=>{try{const r=(await fetch('/__down?bytes=90000000')).body.getReader();for(;;){const x=await r.read();if(x.done){s.d='bitti';break}s.n+=x.value.length;await new Promise(z=>setTimeout(z,500))}}catch(e){s.d='KOPTU '+e.message}})();0`});
const curl=spawn('curl.exe',['-s','-o','NUL','--limit-rate','200k','-w','%{size_download} bayt, cikis %{exitcode}','https://speed.cloudflare.com/__down?bytes=90000000']); let co=''; curl.stdout.on('data',d=>co+=d); let cEnd=null; curl.on('exit',x=>cEnd=at()+' '+x);
const discordOf=()=>new Promise(r=>{const p=spawn('powershell.exe',['-NoProfile','-Command',"$i=(Get-Process Discord -EA SilentlyContinue).Id; $a=@(Get-NetTCPConnection -RemotePort 443 -EA SilentlyContinue | ? { $_.OwningProcess -in $i }); \"sahte $(@($a|? RemoteAddress -eq '195.175.254.2').Count), gerçek açık $(@($a|? { $_.RemoteAddress -ne '195.175.254.2' -and $_.State -eq 'Established' }).Count)\""]); let o='';p.stdout.on('data',d=>o+=d);p.on('exit',()=>r(o.trim()))});
for(;;){ const ev=fs.existsSync(events)?fs.readFileSync(events,'utf8'):''; const last=ev.trim().split('\n').pop()?.slice(34).trim(); if(last==='bitti') break; if(!results[last]){ await sleep(100); continue }
  const s=Date.now(); const r=await Promise.race([site('Page.navigate',{url:'https://discord.com/?'+s}),sleep(last==='hazırlık'?5000:12000).then(()=>null)]); if(!r) await site('Page.stopLoading'); const took=Date.now()-s;
  const d=(await down('Runtime.evaluate',{expression:'JSON.stringify(s)',returnByValue:true})).result?.result?.value; 
  const own=async()=>(await site('Runtime.evaluate',{expression:'location.href',returnByValue:true})).result?.result?.value;
  let self=''; if(last!=='hazırlık'&&(!r||r.result?.errorText)) for(let i=0;i<20&&!self;i++){ await sleep(100); if(String(await own()).startsWith('https://discord.com')) self=` (kendiliğinden ${Date.now()-s} ms'de açıldı)` }
  if(results[last]) results[last].push([!!r&&!r.result?.errorText,s]);
  log(`[${last}] chrome discord: ${r?.result?.errorText||(r?'AÇILDI':'12 sn doldu')}${self} ${took} ms | chrome indirme ${d} | curl ${cEnd??'sürüyor'} | uygulama: ${await discordOf()}`); await sleep(1500) }
const again=results['yeniden açılış']; const on=results['MyDpi açık'], opened=on.filter(x=>x[0]).length, last=(await down('Runtime.evaluate',{expression:'s.d',returnByValue:true})).result?.result?.value;
const ok=results['hazırlık'].every(x=>!x[0])&&on.length>2&&on.slice(1).every(x=>x[0])&&again.length>1&&again.every(x=>x[0])&&!String(last).startsWith('KOPTU')&&(cEnd===null||co.includes('cikis 0'));
log(`MyDpi yokken açılan ${results['hazırlık'].filter(x=>x[0]).length}/${results['hazırlık'].length}, varken ${opened}/${on.length}, yeniden açılışta ${again.filter(x=>x[0]).length}/${again.length}; Chrome indirmesi ${last}, curl ${cEnd??'sürüyor'}`); log(ok?'SONUÇ: BAŞARILI':'SONUÇ: BAŞARISIZ');
curl.kill(); await site('Browser.close'); await sleep(1500); fs.rmSync(dir,{recursive:true,force:true,maxRetries:8,retryDelay:300}); process.exit(ok?0:1)
