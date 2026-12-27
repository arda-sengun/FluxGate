// Pencere kendi başına karar vermez: servisten gelen durumu çizer, isteği iletir.
{
const { invoke } = window.__TAURI__.core;
const $ = id => document.getElementById(id);
const esc = s => String(s).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
let V = null, T = TEXT.tr, panel = null, from = null;
const err = {};

// ---- istekler
const send = (name, args, key) => invoke(name, args).then(state => {
  if (state && V.state) V.state = state;
  err[key] = ''; draw(); return true;
}, e => { err[key] = T.notSaved + e; draw(); return false; });
// Ayar değişiklikleri sırayla: her biri bir öncekinin sonucunun üstüne yapılır.
let queue = Promise.resolve();
const inTurn = task => queue = queue.then(task);
const configure = (change, key) => inTurn(() => {
  if (!V.state) return false;
  const config = structuredClone(V.state.config); change(config);
  return send('configure', { config }, key);
});
const setPrefs = change => inTurn(async () => {
  const prefs = { ...V.prefs }; change(prefs);
  if (await send('set_prefs', { prefs }, 'prefs')) { V.prefs = prefs; draw(); }
});

// ---- girdiler
function cleanSite(text) {
  try {
    // Türkçe harfli adlar da ağdaki yazımına (xn--) çevrilir.
    const host = new URL('http://' + text.trim().replace(/^[a-z]+:\/\//i, '')).hostname.replace(/^www\./, '').replace(/\.$/, '');
    return /^(?=.{4,253}$)([a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?\.)+[a-z][a-z0-9-]*[a-z0-9]$/.test(host) ? host : null;
  } catch { return null; }
}
const cleanApp = text => { const app = text.trim().replace(/^"|"$/g, ''); return /^([a-z]:[\\/])?[^<>"|?*:]+\.exe$/i.test(app) && (/^[a-z]:/i.test(app) || !/[\\/]/.test(app)) ? app : null; };
const FORM = {
  exceptions: text => addSite('exceptions', text),
  hosts: text => addSite('hosts', text),
  rules: text => {
    const app = cleanApp(text);
    if (!app) return fail('rules', T.badApp);
    if (V.state.config.rules.some(r => r.app.toLowerCase() === app.toLowerCase())) return fail('rules', T.sameApp);
    return configure(c => { if (!c.rules.some(r => r.app.toLowerCase() === app.toLowerCase())) c.rules.push({ app, action: 'dokunma' }); }, 'rules');
  },
};
const fail = (key, text) => { err[key] = text; draw(); return Promise.resolve(false); };
function addSite(list, text) {
  const site = cleanSite(text);
  if (!site) return fail(list, T.badSite);
  if (V.state.config[list].includes(site)) return fail(list, T.sameSite);
  return configure(c => { if (!c[list].includes(site)) c[list].push(site); }, list);
}
const drop = (list, value) => configure(c => c[list] = c[list].filter(x => (x.app ?? x) !== value), list);
const packOn = (pack, c) => pack.hosts.every(h => c.hosts.includes(h));
const ACT = {
  mode: v => configure(c => c.mode = v, 'hosts'),
  pack: v => {
    const pack = V.packs.find(p => p.id === v);
    return configure(c => { const on = packOn(pack, c); c.hosts = c.hosts.filter(h => !pack.hosts.includes(h)); if (!on) c.hosts.push(...pack.hosts); }, 'hosts');
  },
  dropExcept: v => drop('exceptions', v), dropSite: v => drop('hosts', v), dropRule: v => drop('rules', v),
  tune: () => send('tune', {}, 'tune'),
  theme: v => setPrefs(p => p.theme = v), lang: v => setPrefs(p => p.lang = v),
  boot: () => configure(c => c.boot = !c.boot, 'prefs'), tray: () => setPrefs(p => p.tray = !p.tray),
  pick: () => $('file').click(),
};

// ---- bölümler
const radio = (name, act, value, items) => `<div class="seg" role="radiogroup" aria-label="${name}">${items.map(([v, t]) =>
  `<button type="button" role="radio" id="${act}-${v}" aria-checked="${v === value}" tabindex="${v === value ? 0 : -1}" data-act="${act}" data-v="${v}">${t}</button>`).join('')}</div>`;
const toggle = (id, act, v, on, label) => `<button type="button" class="sw" role="switch" id="${id}" aria-checked="${on}" aria-label="${esc(label)}" data-act="${act}" data-v="${v}"><i></i></button>`;
const problem = key => `<p class="err" id="err-${key}" role="alert">${esc(err[key] || '')}</p>`;
const add = (key, label, hint) => `<form data-form="${key}"><label for="in-${key}">${label}</label><div><input id="in-${key}" placeholder="${hint}" autocomplete="off" spellcheck="false" aria-describedby="err-${key}"><button type="submit">${T.add}</button></div>${problem(key)}</form>`;
const remove = (act, value) => `<button type="button" class="x" id="${act}-${esc(value)}" data-act="${act}" data-v="${esc(value)}" aria-label="${esc(T.remove(value))}"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 3l10 10M13 3L3 13"/></svg></button>`;
const names = (list, act, none) => list.length ? `<ul class="rows">${list.map(s => `<li><span>${esc(s)}</span>${remove(act, s)}</li>`).join('')}</ul>` : `<p class="none">${none}</p>`;

const PANEL = {
  sites: c => {
    const packed = V.packs.flatMap(p => p.hosts);
    return radio(T.scope, 'mode', c.mode, [['tum-siteler', T.all], ['yalnizca-listem', T.list]]) + (c.mode === 'tum-siteler'
      ? `<h3>${T.except}</h3>${names(c.exceptions, 'dropExcept', T.noExcept)}${add('exceptions', T.addExcept, T.siteHint)}`
      : `<h3>${T.packs}</h3><ul class="rows">${V.packs.map(p => { const name = p.id[0].toUpperCase() + p.id.slice(1); return `<li><span>${name}<small>${T[p.id]}</small></span>${toggle('pack-' + p.id, 'pack', p.id, packOn(p, c), name)}</li>`; }).join('')}</ul>
         <h3>${T.own}</h3>${names(c.hosts.filter(h => !packed.includes(h)), 'dropSite', T.noSites)}${add('hosts', T.addSite, T.siteHint)}`);
  },
  rules: c => (c.rules.length ? `<ul class="rows">${c.rules.map((r, i) => `<li><span>${esc(r.app)}<select id="rule-${i}" data-rule="${esc(r.app)}" aria-label="${esc(T.ruleFor(r.app))}">
      <option value="dokunma"${r.action === 'dokunma' ? ' selected' : ''}>${T.leave}</option><option value="kapat"${r.action === 'kapat' ? ' selected' : ''}>${T.close}</option></select></span>${remove('dropRule', r.app)}</li>`).join('')}</ul>` : `<p class="none">${T.noRules}</p>`)
      + `${add('rules', T.addApp, T.appHint)}<button type="button" class="pick" id="pick" data-act="pick">${T.pick}</button><p class="hint">${T.ruleNote}</p>`,
  tune: c => {
    const run = V.state.tune.running;
    return `<p class="now">${run ? T.tuning : T.methods[c.method] ?? esc(c.method)}</p>${run ? `<progress aria-label="${T.tryAll}" max="${run.total || 1}" value="${run.step}"></progress>` : ''}
      <p class="hint">${run ? T.step(run.step + 1, run.total) : T[V.state.tune]}</p>
      <button type="button" class="big" id="tune" data-act="tune" ${run ? 'disabled' : ''}>${run ? T.tuning : T.findAgain}</button>${problem('tune')}`;
  },
  prefs: c => `<h3>${T.look}</h3>${radio(T.look, 'theme', V.prefs.theme, [['system', T.system], ['light', T.light], ['dark', T.dark]])}
      <h3>${T.language}</h3>${radio(T.language, 'lang', V.prefs.lang, [['system', T.system], ['tr', 'Türkçe'], ['en', 'English']])}
      <ul class="rows">${c ? `<li><span>${T.boot}<small>${T.bootNote}</small></span>${toggle('boot', 'boot', '', c.boot, T.boot)}</li>` : ''}
      <li><span>${T.tray}<small>${T.trayNote}</small></span>${toggle('tray', 'tray', '', V.prefs.tray, T.tray)}</li></ul>${problem('prefs')}
      <p class="hint">${T.noData}</p>`,
};
const NAV = ['sites', 'rules', 'tune', 'prefs'];

// ---- çizim
function put(el, html) {
  if (el.last === html) return;
  const focus = document.activeElement?.id, drafts = [...el.querySelectorAll('input')].map(i => [i.id, i.value]);
  el.innerHTML = html; el.last = html;
  for (const [id, value] of drafts) if ($(id)) $(id).value = value;
  if (focus && document.activeElement?.id !== focus) $(focus)?.focus();
}
const text = (id, value) => { if ($(id).textContent !== value) $(id).textContent = value; };

let clock;
function since() {
  clearTimeout(clock);
  const s = V.state;
  if (s?.power === 'error') { $('since').className = 'why'; text('since', s.error ?? ''); return; }
  $('since').className = '';
  if (s?.power !== 'on' || !s.since) { text('since', ''); return; }
  const m = Math.max(0, Math.floor((Date.now() - s.since) / 60000));
  text('since', m < 1 ? T.justNow : m < 60 ? T.minutes(m) : T.hours(Math.floor(m / 60), m % 60));
  // Dakikada bir, yalnızca pencere görünürken.
  if (!document.hidden) clock = setTimeout(since, 60000 - (Date.now() - s.since) % 60000);
}

function draw() {
  const root = document.documentElement, s = V.state, c = s?.config;
  T = V.turkish ? TEXT.tr : TEXT.en;
  root.lang = V.turkish ? 'tr' : 'en';
  if (V.prefs.theme === 'system') delete root.dataset.theme; else root.dataset.theme = V.prefs.theme;
  const now = s ? s.power : V.problem;
  root.dataset.power = now;
  text('title', T[now]);
  text('more', now === 'on' && s.tune.running ? T.searching : now === 'on' && s.tune === 'not-found' ? T['not-found'] : now === 'on' ? (c.mode === 'tum-siteler' ? T.onAll : T.onList) : now === 'paused' ? T.pausedMore(s.app) : T[now + 'More']);
  since();
  const busy = ['starting', 'stopping'].includes(now), ring = $('power');
  text('power', ['error', 'taken'].includes(now) ? T.retry : busy ? T[now] : ['on', 'paused'].includes(now) ? T.turnOff : T.turnOn);
  // Açılırken de basılabilir: vazgeçen kullanıcı beklemesin.
  ring.disabled = !s || now === 'stopping'; ring.setAttribute('aria-busy', busy);
  setFlow(now === 'on' ? 1 : now === 'starting' ? .35 : 0);
  const brief = { sites: c && (c.mode === 'tum-siteler' ? T.allBrief(c.exceptions.length) : T.listBrief), rules: c && T.rulesBrief(c.rules.length), tune: c && (s.tune.running ? T.tuning : T.auto), prefs: '' };
  $('nav').setAttribute('aria-label', T.sections);
  put($('nav'), NAV.map(n => `<button type="button" id="go-${n}" data-go="${n}" ${n !== 'prefs' && !s ? 'disabled' : ''}>${T[n]}<span>${brief[n] ?? ''}</span></button>`).join(''));
  text('back-text', T.back);
  if (panel) {
    $('sheet').setAttribute('aria-label', T[panel]);
    put($('slot'), `<h2>${T[panel]}</h2>` + (s || panel === 'prefs' ? PANEL[panel](c) : `<p class="none">${T[now + 'More']}</p>`));
  }
}

// ---- olaylar
const close = () => { $('sheet').classList.remove('open'); document.querySelector('.home').classList.remove('away'); if (from) $(from)?.focus(); from = null; };
document.addEventListener('click', e => {
  const act = e.target.closest('[data-act]'), go = e.target.closest('[data-go]');
  if (act) ACT[act.dataset.act](act.dataset.v);
  else if (go) {
    from = go.id; panel = go.dataset.go; for (const k in err) err[k] = '';
    $('slot').last = null; $('slot').innerHTML = ''; draw();
    $('sheet').classList.add('open'); document.querySelector('.home').classList.add('away'); $('sheet').scrollTop = 0; $('back').focus({ preventScroll: true });
  } else if (e.target.closest('#back')) close();
  else if (e.target.closest('#power')) send('power', { on: !['on', 'starting', 'paused'].includes(V.state.power) }, 'power');
});
document.addEventListener('change', e => {
  const app = e.target.dataset.rule;
  if (app !== undefined) { const action = e.target.value; configure(c => { const rule = c.rules.find(r => r.app === app); if (rule) rule.action = action; }, 'rules'); }
  if (e.target.id === 'file' && e.target.files[0]) { const { name } = e.target.files[0]; e.target.value = ''; FORM.rules(name); }
});
document.addEventListener('submit', async e => {
  e.preventDefault(); const key = e.target.dataset.form, value = $('in-' + key).value;
  if (await FORM[key](value) && $('in-' + key)?.value === value) $('in-' + key).value = '';
});
document.addEventListener('keydown', e => {
  if (e.key === 'Escape' && panel) close();
  if (e.target.role !== 'radio' || !/^Arrow/.test(e.key)) return;
  const all = [...e.target.parentElement.children], n = /Right|Down/.test(e.key) ? 1 : -1;
  const next = all[(all.indexOf(e.target) + n + all.length) % all.length]; next.focus(); next.click(); e.preventDefault();
});
document.addEventListener('contextmenu', e => { if (e.target.tagName !== 'INPUT') e.preventDefault(); });
document.addEventListener('visibilitychange', () => { if (V) since(); });

const show = view => { V = view; draw(); };
window.__TAURI__.event.listen('durum', e => show(e.payload)).then(() => invoke('look')).then(show);
}
