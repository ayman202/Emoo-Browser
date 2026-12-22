// طبقة DOM / BOM مكتوبة بـ JavaScript فوق دوال Rust الأولية (__*).
(function (g) {
  'use strict';
  const wrappers = new Map();
  const kebab = (s) => s.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
  const camel = (s) => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase());

  class EventTarget {
    addEventListener(t, f, o) {
      if (typeof f !== 'function' && !(f && typeof f.handleEvent === 'function')) return;
      if (!this.__l) this.__l = Object.create(null);
      const once = !!(o && typeof o === 'object' && o.once);
      (this.__l[t] || (this.__l[t] = [])).push({ f, once });
    }
    removeEventListener(t, f) {
      const a = this.__l && this.__l[t];
      if (!a) return;
      const i = a.findIndex((x) => x.f === f);
      if (i >= 0) a.splice(i, 1);
    }
    dispatchEvent(e) { return dispatch(this, e); }
  }

  class Event {
    constructor(type, init) {
      init = init || {};
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.composed = !!init.composed;
      this.defaultPrevented = false;
      this.target = null;
      this.currentTarget = null;
      this.eventPhase = 0;
      this.isTrusted = false;
      this.timeStamp = __now();
      this.__stop = false;
      this.__stopImm = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this.__stop = true; }
    stopImmediatePropagation() { this.__stop = true; this.__stopImm = true; }
    composedPath() { return []; }
  }
  class CustomEvent extends Event {
    constructor(t, i) { super(t, i); this.detail = (i && i.detail !== undefined) ? i.detail : null; }
  }
  class UIEvent extends Event {}
  class MouseEvent extends UIEvent {
    constructor(t, i) {
      super(t, i); i = i || {};
      this.clientX = i.clientX || 0; this.clientY = i.clientY || 0;
      this.pageX = this.clientX; this.pageY = this.clientY;
      this.button = i.button || 0; this.ctrlKey = !!i.ctrlKey; this.shiftKey = !!i.shiftKey; this.altKey = !!i.altKey;
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(t, i) { super(t, i); i = i || {}; this.key = i.key || ''; this.code = i.code || ''; }
  }

  function parentOf(n) {
    if (n === g) return null;
    if (n === document) return g;
    return n.parentNode;
  }

  function runHandler(n, fn, e) {
    try {
      const r = typeof fn === 'function' ? fn.call(n, e) : fn.handleEvent(e);
      return r;
    } catch (err) {
      __log('error', 'Uncaught (in event handler): ' + err);
    }
  }

  function dispatch(target, e) {
    e.target = target;
    const path = [];
    for (let n = target; n; n = parentOf(n)) path.push(n);
    for (let i = 0; i < path.length; i++) {
      const n = path[i];
      if (i > 0 && !e.bubbles) break;
      e.currentTarget = n;
      e.eventPhase = i === 0 ? 2 : 3;
      const L = n.__l && n.__l[e.type];
      if (L) {
        for (const l of L.slice()) {
          if (l.once) n.removeEventListener(e.type, l.f);
          runHandler(n, l.f, e);
          if (e.__stopImm) break;
        }
      }
      const on = n['on' + e.type];
      if (typeof on === 'function') {
        if (runHandler(n, on, e) === false) e.preventDefault();
      } else if (n.nodeType === 1) {
        const code = n.getAttribute('on' + e.type);
        if (code) {
          try {
            if (!n.__inl) n.__inl = {};
            const f = n.__inl[e.type] || (n.__inl[e.type] = new Function('event', code));
            if (f.call(n, e) === false) e.preventDefault();
          } catch (err) { __log('error', 'Uncaught (in inline handler): ' + err); }
        }
      }
      if (e.__stop) break;
    }
    e.currentTarget = null;
    return !e.defaultPrevented;
  }

  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = wrappers.get(id);
    if (!w) {
      const k = __kind(id);
      w = k === 1 ? new Element(id) : k === 3 ? new Text(id) : k === 8 ? new Comment(id) : new Node(id);
      wrappers.set(id, w);
    }
    return w;
  }
  const idOf = (n) => (n && n.__id !== undefined ? n.__id : -1);

  class Node extends EventTarget {
    constructor(id) { super(); Object.defineProperty(this, '__id', { value: id }); }
    get nodeType() { return __kind(this.__id); }
    get nodeName() { return this.nodeType === 3 ? '#text' : this.nodeType === 8 ? '#comment' : this.nodeType === 9 ? '#document' : __tag(this.__id).toUpperCase(); }
    get parentNode() { return wrap(__parent(this.__id)); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get childNodes() { return __children(this.__id).map(wrap); }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { const c = this.childNodes; return c[c.length - 1] || null; }
    get nextSibling() { const p = this.parentNode; if (!p) return null; const c = p.childNodes; const i = c.findIndex((x) => x.__id === this.__id); return c[i + 1] || null; }
    get previousSibling() { const p = this.parentNode; if (!p) return null; const c = p.childNodes; const i = c.findIndex((x) => x.__id === this.__id); return i > 0 ? c[i - 1] : null; }
    get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
    get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
    get ownerDocument() { return document; }
    get isConnected() { let n = this; while (n) { if (n === document) return true; n = n.parentNode; } return false; }
    get textContent() { return __text(this.__id); }
    set textContent(v) { __setText(this.__id, v === null || v === undefined ? '' : String(v)); }
    get nodeValue() { return this.nodeType === 1 ? null : __data(this.__id); }
    set nodeValue(v) { if (this.nodeType !== 1) __setData(this.__id, String(v)); }
    hasChildNodes() { return this.childNodes.length > 0; }
    contains(o) { for (let n = o; n; n = n.parentNode) if (n === this) return true; return false; }
    appendChild(c) {
      if (c && c.__frag) { for (const k of c.childNodes) this.appendChild(k); return c; }
      __append(this.__id, idOf(c)); return c;
    }
    insertBefore(c, r) {
      if (!r) return this.appendChild(c);
      if (c && c.__frag) { for (const k of c.childNodes) this.insertBefore(k, r); return c; }
      __insertBefore(this.__id, idOf(c), idOf(r)); return c;
    }
    removeChild(c) { if (c && c.parentNode === this) __remove(c.__id); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) { return wrap(__clone(this.__id, !!deep)); }
    remove() { __remove(this.__id); }
  }

  class Text extends Node {
    get data() { return __data(this.__id); }
    set data(v) { __setData(this.__id, String(v)); }
    get wholeText() { return this.data; }
  }
  class Comment extends Node {
    get data() { return __data(this.__id); }
    set data(v) { __setData(this.__id, String(v)); }
  }

  function parseStyle(s) {
    const m = new Map();
    for (const part of String(s || '').split(';')) {
      const i = part.indexOf(':');
      if (i > 0) m.set(part.slice(0, i).trim().toLowerCase(), part.slice(i + 1).trim());
    }
    return m;
  }
  function styleProxy(el) {
    const get = () => parseStyle(el.getAttribute('style'));
    const set = (m) => el.setAttribute('style', Array.from(m).map(([k, v]) => k + ': ' + v).join('; '));
    const api = {
      setProperty(k, v) { const m = get(); if (v === '' || v === null || v === undefined) m.delete(k); else m.set(k, String(v)); set(m); },
      getPropertyValue(k) { return get().get(k) || ''; },
      removeProperty(k) { const m = get(); const v = m.get(k) || ''; m.delete(k); set(m); return v; },
    };
    return new Proxy(api, {
      get(t, p) {
        if (p === 'cssText') return el.getAttribute('style') || '';
        if (p in t) return t[p];
        if (typeof p !== 'string') return undefined;
        return get().get(kebab(p)) || '';
      },
      set(t, p, v) {
        if (p === 'cssText') { el.setAttribute('style', String(v)); return true; }
        if (typeof p === 'string') t.setProperty(kebab(p), v);
        return true;
      },
    });
  }
  function datasetProxy(el) {
    return new Proxy({}, {
      get(t, p) { if (typeof p !== 'string') return undefined; const v = el.getAttribute('data-' + kebab(p)); return v === null ? undefined : v; },
      set(t, p, v) { el.setAttribute('data-' + kebab(String(p)), String(v)); return true; },
      has(t, p) { return el.hasAttribute('data-' + kebab(String(p))); },
      deleteProperty(t, p) { el.removeAttribute('data-' + kebab(String(p))); return true; },
    });
  }
  class ClassList {
    constructor(el) { this.el = el; }
    _a() { return (this.el.getAttribute('class') || '').split(/\s+/).filter(Boolean); }
    _s(a) { this.el.setAttribute('class', a.join(' ')); }
    get length() { return this._a().length; }
    get value() { return this.el.getAttribute('class') || ''; }
    add(...c) { const a = this._a(); for (const x of c) if (!a.includes(x)) a.push(x); this._s(a); }
    remove(...c) { this._s(this._a().filter((x) => !c.includes(x))); }
    toggle(c, force) {
      const a = this._a(); const has = a.includes(c);
      const want = force === undefined ? !has : !!force;
      if (want && !has) a.push(c); if (!want && has) a.splice(a.indexOf(c), 1);
      this._s(a); return want;
    }
    contains(c) { return this._a().includes(c); }
    replace(o, n) { const a = this._a(); const i = a.indexOf(o); if (i < 0) return false; a[i] = n; this._s(a); return true; }
    item(i) { const v = this._a()[i]; return v === undefined ? null : v; }
    forEach(f) { this._a().forEach(f); }
    toString() { return this.value; }
    [Symbol.iterator]() { return this._a()[Symbol.iterator](); }
  }

  class Element extends Node {
    get tagName() { return __tag(this.__id).toUpperCase(); }
    get localName() { return __tag(this.__id); }
    get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.children[0] || null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get attributes() { return __attrNames(this.__id).map((n) => ({ name: n, value: __attr(this.__id, n) })); }
    get className() { return this.getAttribute('class') || ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { return new ClassList(this); }
    get style() { return styleProxy(this); }
    get dataset() { return datasetProxy(this); }
    get innerHTML() { return __innerHTML(this.__id); }
    set innerHTML(v) { __setInnerHTML(this.__id, String(v)); }
    get outerHTML() { return __outerHTML(this.__id); }
    get innerText() { return __text(this.__id); }
    set innerText(v) { __setText(this.__id, String(v)); }
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get offsetWidth() { return Math.round(__rect(this.__id)[2]); } get offsetHeight() { return Math.round(__rect(this.__id)[3]); }
    get offsetTop() { return Math.round(__rect(this.__id)[1]); } get offsetLeft() { return Math.round(__rect(this.__id)[0]); }
    get clientWidth() { return Math.round(__rect(this.__id)[2]); } get clientHeight() { return Math.round(__rect(this.__id)[3]); }
    get scrollTop() { return 0; } set scrollTop(v) {}
    get scrollHeight() { return 0; } get scrollWidth() { return 0; }
    getAttribute(n) { return __attr(this.__id, String(n).toLowerCase()); }
    setAttribute(n, v) { __setAttr(this.__id, String(n).toLowerCase(), String(v)); }
    removeAttribute(n) { __removeAttr(this.__id, String(n).toLowerCase()); }
    hasAttribute(n) { return __attr(this.__id, String(n).toLowerCase()) !== null; }
    toggleAttribute(n, force) {
      const has = this.hasAttribute(n);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.setAttribute(n, ''); else if (!want && has) this.removeAttribute(n);
      return want;
    }
    getAttributeNames() { return __attrNames(this.__id); }
    querySelector(s) { return wrap(__query(this.__id, String(s), false)[0]); }
    querySelectorAll(s) { return __query(this.__id, String(s), true).map(wrap); }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName(c) { return this.querySelectorAll('.' + String(c).trim().split(/\s+/).join('.')); }
    matches(s) { return __matches(this.__id, String(s)); }
    closest(s) { return wrap(__closest(this.__id, String(s))); }
    append(...n) { for (const x of n) this.appendChild(typeof x === 'object' ? x : document.createTextNode(String(x))); }
    prepend(...n) { const f = this.firstChild; for (const x of n) this.insertBefore(typeof x === 'object' ? x : document.createTextNode(String(x)), f); }
    before(...n) { const p = this.parentNode; if (p) for (const x of n) p.insertBefore(typeof x === 'object' ? x : document.createTextNode(String(x)), this); }
    after(...n) { const p = this.parentNode; if (!p) return; const nx = this.nextSibling; for (const x of n) p.insertBefore(typeof x === 'object' ? x : document.createTextNode(String(x)), nx); }
    replaceWith(...n) { this.before(...n); this.remove(); }
    replaceChildren(...n) { for (const c of this.childNodes) __remove(c.__id); this.append(...n); }
    insertAdjacentHTML(pos, html) {
      const tmp = document.createElement('div'); tmp.innerHTML = html; const kids = tmp.childNodes;
      if (pos === 'beforeend') kids.forEach((k) => this.appendChild(k));
      else if (pos === 'afterbegin') { const f = this.firstChild; kids.forEach((k) => this.insertBefore(k, f)); }
      else if (pos === 'beforebegin') { const p = this.parentNode; if (p) kids.forEach((k) => p.insertBefore(k, this)); }
      else if (pos === 'afterend') { const p = this.parentNode; const nx = this.nextSibling; if (p) kids.forEach((k) => p.insertBefore(k, nx)); }
    }
    insertAdjacentElement(pos, el) { const tmp = this; if (pos === 'beforeend') tmp.appendChild(el); else if (pos === 'afterbegin') tmp.insertBefore(el, tmp.firstChild); else if (pos === 'beforebegin') tmp.before(el); else tmp.after(el); return el; }
    click() { __nativeEvent(this.__id, 'click', 0, 0); }
    submit() { __submitForm(this.__id); }
    requestSubmit() { if (dispatch(this, new Event('submit', { bubbles: true, cancelable: true }))) __submitForm(this.__id); }
    reset() {}
    focus() {} blur() {} scrollIntoView() {} select() {}
    getBoundingClientRect() { const r = __rect(this.__id); const y = r[1] - __scrollY(); return { x: r[0], y, top: y, left: r[0], right: r[0] + r[2], bottom: y + r[3], width: r[2], height: r[3] }; }
    getClientRects() { return []; }
    animate() { return { cancel() {}, finish() {}, onfinish: null }; }
    attachShadow() { return this; }
  }
  for (const p of ['title', 'lang', 'dir', 'href', 'src', 'alt', 'name', 'type', 'value', 'placeholder', 'rel', 'target', 'action', 'method', 'width', 'height', 'content', 'charset']) {
    Object.defineProperty(Element.prototype, p, {
      get() { const v = this.getAttribute(p); return v === null ? '' : v; },
      set(v) { this.setAttribute(p, v); },
      configurable: true,
    });
  }
  for (const p of ['checked', 'disabled', 'selected', 'required', 'readonly', 'multiple', 'autofocus', 'async', 'defer']) {
    Object.defineProperty(Element.prototype, p, {
      get() { return this.hasAttribute(p); },
      set(v) { this.toggleAttribute(p, !!v); },
      configurable: true,
    });
  }
  Object.defineProperty(Element.prototype, 'htmlFor', { get() { return this.getAttribute('for') || ''; }, set(v) { this.setAttribute('for', v); } });
  Object.defineProperty(Element.prototype, 'id', { get() { return this.getAttribute('id') || ''; }, set(v) { this.setAttribute('id', v); } });

  class Document extends Node {
    get nodeType() { return 9; }
    get documentElement() { return this.querySelector('html'); }
    get head() { return this.querySelector('head'); }
    get body() { return this.querySelector('body'); }
    get title() { const t = this.querySelector('title'); return t ? t.textContent.trim() : ''; }
    set title(v) {
      let t = this.querySelector('title');
      if (!t) { t = this.createElement('title'); const h = this.head; if (h) h.appendChild(t); }
      t.textContent = String(v);
    }
    get URL() { return __baseURL(); }
    get documentURI() { return __baseURL(); }
    get location() { return g.location; }
    get defaultView() { return g; }
    get activeElement() { return this.body; }
    get referrer() { return ''; }
    get characterSet() { return 'UTF-8'; }
    get contentType() { return 'text/html'; }
    get compatMode() { return 'CSS1Compat'; }
    get currentScript() { return null; }
    get scripts() { return this.querySelectorAll('script'); }
    get images() { return this.querySelectorAll('img'); }
    get links() { return this.querySelectorAll('a[href]'); }
    get forms() { return this.querySelectorAll('form'); }
    get cookie() { return this.__cookie || ''; }
    set cookie(v) { const kv = String(v).split(';')[0]; const k = kv.split('=')[0].trim(); const m = (this.__cookie || '').split('; ').filter((x) => x && x.split('=')[0] !== k); m.push(kv.trim()); this.__cookie = m.join('; '); }
    createElement(t) { return wrap(__create(String(t).toLowerCase())); }
    createElementNS(ns, t) { return this.createElement(t); }
    createTextNode(s) { return wrap(__createText(String(s))); }
    createComment(s) { return wrap(__createComment(String(s))); }
    createDocumentFragment() { const f = this.createElement('div'); Object.defineProperty(f, '__frag', { value: true }); return f; }
    createEvent(t) { return new Event(''); }
    getElementById(id) { return wrap(__byId(String(id))); }
    querySelector(s) { return wrap(__query(0, String(s), false)[0]); }
    querySelectorAll(s) { return __query(0, String(s), true).map(wrap); }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName(c) { return this.querySelectorAll('.' + String(c).trim().split(/\s+/).join('.')); }
    getElementsByName(n) { return this.querySelectorAll('[name="' + n + '"]'); }
    hasFocus() { return true; }
    write() { __log('warn', 'document.write غير مدعوم'); }
    writeln() {}
    open() {} close() {}
    get readyState() { return __readyState(); }
    createRange() { return { setStart() {}, setEnd() {}, selectNodeContents() {}, collapse() {}, getBoundingClientRect() { return { top: 0, left: 0, width: 0, height: 0 }; }, createContextualFragment: (h) => { const f = document.createDocumentFragment(); f.innerHTML = h; return f; } }; }
  }
  const document = new Document(0);
  wrappers.set(0, document);

  // ───── نافذة / BOM ─────
  const fmt = (v) => {
    if (typeof v === 'string') return v;
    try { if (v instanceof Error) return String(v.stack || v); if (typeof v === 'object' && v !== null) return JSON.stringify(v); } catch (e) {}
    return String(v);
  };
  const logger = (lvl) => (...a) => __log(lvl, a.map(fmt).join(' '));
  g.console = { log: logger('log'), info: logger('info'), warn: logger('warn'), error: logger('error'), debug: logger('debug'), trace: logger('debug'), table: logger('log'), group() {}, groupEnd() {}, time() {}, timeEnd() {}, assert() {}, clear() {}, dir: logger('log') };

  const timers = [];
  let tid = 1;
  g.setTimeout = (fn, ms, ...a) => { const id = tid++; timers.push({ id, fn, at: __now() + Math.max(0, +ms || 0), a, every: null }); return id; };
  g.setInterval = (fn, ms, ...a) => { const id = tid++; const e = Math.max(4, +ms || 0); timers.push({ id, fn, at: __now() + e, a, every: e }); return id; };
  g.clearTimeout = g.clearInterval = (id) => { const i = timers.findIndex((t) => t.id === id); if (i >= 0) timers.splice(i, 1); };
  g.requestAnimationFrame = (fn) => g.setTimeout(() => fn(__now()), 16);
  g.cancelAnimationFrame = g.clearTimeout;
  g.requestIdleCallback = (fn) => g.setTimeout(() => fn({ didTimeout: false, timeRemaining: () => 10 }), 1);
  g.cancelIdleCallback = g.clearTimeout;
  g.queueMicrotask = (fn) => Promise.resolve().then(fn);
  g.__tick = () => {
    let ran = 0;
    for (;;) {
      const now = __now();
      let best = -1;
      for (let i = 0; i < timers.length; i++) if (timers[i].at <= now && (best < 0 || timers[i].at < timers[best].at)) best = i;
      if (best < 0 || ran++ > 300) break;
      const t = timers[best];
      if (t.every) t.at = now + t.every; else timers.splice(best, 1);
      try { typeof t.fn === 'function' ? t.fn(...t.a) : (0, eval)(String(t.fn)); } catch (e) { __log('error', 'Uncaught (in timer): ' + e); }
    }
    if (!timers.length) return -1;
    return Math.max(0, Math.min(...timers.map((t) => t.at)) - __now());
  };
  g.__nativeEvent = (id, type, x, y) => {
    const n = wrap(id);
    if (!n) return true;
    const e = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
    e.isTrusted = true;
    return dispatch(n, e);
  };
  g.__simple = (id, type) => { const n = wrap(id); if (!n) return true; return dispatch(n, new Event(type, { bubbles: true, cancelable: true })); };
  g.__fire = (target, type) => {
    const r = dispatch(target === 'window' ? g : document, new Event(type));
    if (target === 'window' && type === 'load') {
      const b = document.body; const code = b && b.getAttribute('onload');
      if (code) { try { new Function('event', code).call(g, new Event('load')); } catch (e) { __log('error', 'body onload: ' + e); } }
    }
    return r;
  };

  const loc = {
    get href() { return __baseURL(); }, set href(v) { __nav(String(v)); },
    assign(v) { __nav(String(v)); }, replace(v) { __nav(String(v)); }, reload() { __reload(); },
    get hash() { const h = __baseURL().split('#')[1]; return h ? '#' + h : ''; },
    set hash(v) { __nav('#' + String(v).replace(/^#/, '')); },
    get search() { const m = __baseURL().replace(/#.*/, '').split('?')[1]; return m ? '?' + m : ''; },
    get pathname() { const m = __baseURL().replace(/[#?].*/, '').match(/^[a-z][a-z0-9+.-]*:\/\/[^/]*(\/.*)?$/i); return m && m[1] ? m[1] : '/'; },
    get host() { const m = __baseURL().match(/^[a-z][a-z0-9+.-]*:\/\/([^/?#]*)/i); return m ? m[1] : ''; },
    get hostname() { return this.host.replace(/:\d+$/, ''); },
    get port() { const m = this.host.match(/:(\d+)$/); return m ? m[1] : ''; },
    get protocol() { const m = __baseURL().match(/^([a-z][a-z0-9+.-]*:)/i); return m ? m[1] : ''; },
    get origin() { return this.protocol + '//' + this.host; },
    toString() { return __baseURL(); },
  };
  g.location = loc;
  g.history = { length: 1, state: null, pushState() {}, replaceState() {}, back() { __log('warn', 'history.back غير مدعوم'); }, forward() {}, go() {} };
  g.navigator = { userAgent: __ua(), language: 'ar', languages: ['ar', 'en'], platform: 'RustBrowser', onLine: true, cookieEnabled: false, hardwareConcurrency: 4, maxTouchPoints: 0, vendor: '', clipboard: { writeText: () => Promise.resolve() } };
  g.screen = { width: 1920, height: 1080, availWidth: 1920, availHeight: 1080, colorDepth: 24, pixelDepth: 24 };
  g.performance = { now: () => __now(), mark() {}, measure() {}, timing: {}, getEntriesByType: () => [] };
  g.getComputedStyle = (el) => styleProxy(el);
  g.matchMedia = (q) => ({ matches: false, media: String(q), addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, onchange: null });
  g.scrollTo = g.scrollBy = g.scroll = () => {};
  Object.defineProperty(g, 'scrollY', { get: () => __scrollY(), configurable: true });
  Object.defineProperty(g, 'pageYOffset', { get: () => __scrollY(), configurable: true });
  g.alert = (m) => __log('log', '[alert] ' + m);
  g.confirm = (m) => { __log('log', '[confirm] ' + m); return false; };
  g.prompt = (m) => { __log('log', '[prompt] ' + m); return null; };
  g.open = () => null; g.close = () => {}; g.focus = () => {}; g.blur = () => {};
  g.postMessage = () => {};
  // ───── fetch / XMLHttpRequest (فوق دالة Rust الأولية __netStart) ─────
  const netCbs = new Map();
  let netId = 1;
  g.__netDone = (id, ok, status, statusText, hdrs, body, url, err) => {
    const cb = netCbs.get(id); netCbs.delete(id);
    if (cb) cb({ ok, status, statusText, hdrs, body, url, err });
  };
  function netRequest(url, method, headers, body) {
    return new Promise((resolve) => {
      const id = netId++;
      netCbs.set(id, resolve);
      const h = Object.keys(headers).map((k) => k + ':' + String(headers[k]).replace(/\n/g, ' ')).join('\n');
      __netStart(id, String(url), String(method || 'GET'), h, body === null || body === undefined ? null : String(body));
    });
  }
  const absUrl = (u) => new URL(String(u), __baseURL()).href;
  class Headers {
    constructor(init) {
      this._m = new Map();
      if (init instanceof Headers) init._m.forEach((v, k) => this._m.set(k, v));
      else if (Array.isArray(init)) init.forEach(([k, v]) => this.append(k, v));
      else if (init && typeof init === 'object') Object.keys(init).forEach((k) => this.append(k, init[k]));
    }
    get(k) { const v = this._m.get(String(k).toLowerCase()); return v === undefined ? null : v; }
    set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); }
    append(k, v) { k = String(k).toLowerCase(); this._m.set(k, this._m.has(k) ? this._m.get(k) + ', ' + v : String(v)); }
    has(k) { return this._m.has(String(k).toLowerCase()); }
    delete(k) { this._m.delete(String(k).toLowerCase()); }
    forEach(f) { this._m.forEach((v, k) => f(v, k, this)); }
    entries() { return this._m.entries(); }
    keys() { return this._m.keys(); }
    values() { return this._m.values(); }
    [Symbol.iterator]() { return this._m.entries(); }
  }
  const parseHeaders = (s) => { const h = new Headers(); String(s || '').split('\n').forEach((l) => { const i = l.indexOf(':'); if (i > 0) h.append(l.slice(0, i).trim(), l.slice(i + 1).trim()); }); return h; };
  class Response {
    constructor(body, init) {
      init = init || {};
      this._body = body === null || body === undefined ? '' : String(body);
      this.status = init.status === undefined ? 200 : init.status;
      this.statusText = init.statusText || '';
      this.ok = this.status >= 200 && this.status < 300;
      this.headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
      this.url = init.url || '';
      this.redirected = false; this.type = 'basic'; this.bodyUsed = false;
    }
    text() { this.bodyUsed = true; return Promise.resolve(this._body); }
    json() { this.bodyUsed = true; return Promise.resolve().then(() => JSON.parse(this._body)); }
    arrayBuffer() { const s = this._body; const b = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) b[i] = s.charCodeAt(i) & 255; return Promise.resolve(b.buffer); }
    blob() { return Promise.resolve({ size: this._body.length, type: this.headers.get('content-type') || '', text: () => Promise.resolve(this._body) }); }
    clone() { return new Response(this._body, { status: this.status, statusText: this.statusText, headers: this.headers, url: this.url }); }
  }
  class Request {
    constructor(input, init) {
      init = init || {};
      this.url = typeof input === 'string' ? input : input.url;
      this.method = (init.method || (input && input.method) || 'GET').toUpperCase();
      this.headers = new Headers(init.headers || (input && input.headers));
      this.body = init.body === undefined ? null : init.body;
    }
  }
  class FormData {
    constructor(form) {
      this._p = [];
      if (form && form.querySelectorAll) {
        for (const el of form.querySelectorAll('input,select,textarea')) {
          const n = el.getAttribute('name'); if (!n || el.hasAttribute('disabled')) continue;
          const t = (el.getAttribute('type') || '').toLowerCase();
          if ((t === 'checkbox' || t === 'radio') && !el.hasAttribute('checked')) continue;
          if (t === 'submit' || t === 'button' || t === 'reset' || t === 'file') continue;
          this._p.push([n, el.tagName === 'TEXTAREA' ? el.textContent : (el.getAttribute('value') || '')]);
        }
      }
    }
    append(k, v) { this._p.push([k, String(v)]); }
    set(k, v) { this.delete(k); this.append(k, v); }
    get(k) { const e = this._p.find((x) => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._p.filter((x) => x[0] === k).map((x) => x[1]); }
    has(k) { return this._p.some((x) => x[0] === k); }
    delete(k) { this._p = this._p.filter((x) => x[0] !== k); }
    entries() { return this._p[Symbol.iterator](); }
    forEach(f) { this._p.forEach(([k, v]) => f(v, k, this)); }
    [Symbol.iterator]() { return this._p[Symbol.iterator](); }
  }
  g.fetch = (input, init) => {
    init = init || {};
    const req = input instanceof Request ? input : null;
    let url;
    try { url = absUrl(req ? req.url : (input && input.href) || input); } catch (e) { return Promise.reject(new TypeError('Failed to fetch: رابط غير صالح')); }
    const method = (init.method || (req && req.method) || 'GET').toUpperCase();
    const hdrs = {};
    new Headers(init.headers || (req && req.headers)).forEach((v, k) => { hdrs[k] = v; });
    let body = init.body !== undefined ? init.body : req ? req.body : null;
    if (body instanceof URLSearchParams) { body = body.toString(); if (!hdrs['content-type']) hdrs['content-type'] = 'application/x-www-form-urlencoded;charset=UTF-8'; }
    else if (body instanceof FormData) { body = new URLSearchParams(body._p.reduce((o, [k, v]) => { o[k] = v; return o; }, {})).toString(); hdrs['content-type'] = 'application/x-www-form-urlencoded;charset=UTF-8'; }
    else if (body !== null && typeof body === 'object') { body = JSON.stringify(body); }
    if (method === 'GET' || method === 'HEAD') body = null;
    return netRequest(url, method, hdrs, body).then((r) => {
      if (r.err) throw new TypeError('Failed to fetch: ' + r.err);
      return new Response(r.body, { status: r.status, statusText: r.statusText, headers: parseHeaders(r.hdrs), url: r.url });
    });
  };
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseText = ''; this.response = ''; this.responseURL = ''; this.responseType = ''; this.timeout = 0; this.withCredentials = false; this._h = {}; this._rh = new Headers(); this.upload = new EventTarget(); }
    open(m, u) { this._m = m; this._u = absUrl(u); this.readyState = 1; this._ev('readystatechange'); }
    setRequestHeader(k, v) { this._h[String(k).toLowerCase()] = v; }
    getResponseHeader(k) { return this._rh.get(k); }
    getAllResponseHeaders() { let s = ''; this._rh.forEach((v, k) => { s += k + ': ' + v + '\r\n'; }); return s; }
    overrideMimeType() {}
    abort() { this._aborted = true; }
    _ev(t) {
      const e = new Event(t); e.target = this; e.currentTarget = this;
      const on = this['on' + t]; if (typeof on === 'function') { try { on.call(this, e); } catch (err) { __log('error', 'XHR handler: ' + err); } }
      const L = this.__l && this.__l[t]; if (L) for (const l of L.slice()) { try { typeof l.f === 'function' ? l.f.call(this, e) : l.f.handleEvent(e); } catch (err) { __log('error', 'XHR listener: ' + err); } }
    }
    send(body) {
      let b = body === undefined ? null : body;
      if (b instanceof URLSearchParams) b = b.toString();
      else if (b instanceof FormData) b = new URLSearchParams(b._p.reduce((o, [k, v]) => { o[k] = v; return o; }, {})).toString();
      else if (b !== null && typeof b === 'object') b = JSON.stringify(b);
      if (this._m && (this._m.toUpperCase() === 'GET' || this._m.toUpperCase() === 'HEAD')) b = null;
      netRequest(this._u, this._m, this._h, b).then((r) => {
        if (this._aborted) return;
        this.readyState = 2; this._ev('readystatechange');
        if (r.err) { this.readyState = 4; this.status = 0; this._ev('readystatechange'); this._ev('error'); this._ev('loadend'); return; }
        this.status = r.status; this.statusText = r.statusText; this.responseURL = r.url; this._rh = parseHeaders(r.hdrs);
        this.responseText = r.body;
        if (this.responseType === 'json') { try { this.response = JSON.parse(r.body); } catch (e) { this.response = null; } } else this.response = r.body;
        this.readyState = 3; this._ev('readystatechange');
        this.readyState = 4; this._ev('readystatechange'); this._ev('load'); this._ev('loadend');
      });
    }
  }
  XMLHttpRequest.UNSENT = 0; XMLHttpRequest.OPENED = 1; XMLHttpRequest.HEADERS_RECEIVED = 2; XMLHttpRequest.LOADING = 3; XMLHttpRequest.DONE = 4;
  g.XMLHttpRequest = XMLHttpRequest; g.Headers = Headers; g.Response = Response; g.Request = Request; g.FormData = FormData;
  g.navigator.sendBeacon = () => true;
  class Observer { constructor() {} observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } }
  g.MutationObserver = g.IntersectionObserver = g.ResizeObserver = g.PerformanceObserver = Observer;
  g.customElements = { define() {}, get() { return undefined; }, whenDefined() { return Promise.resolve(); } };
  g.CSS = { supports: () => false, escape: (s) => String(s) };
  g.Image = function () { return document.createElement('img'); };
  g.localStorage = makeStorage(); g.sessionStorage = makeStorage();
  function makeStorage() {
    const d = new Map();
    return { getItem: (k) => (d.has(String(k)) ? d.get(String(k)) : null), setItem: (k, v) => { d.set(String(k), String(v)); }, removeItem: (k) => { d.delete(String(k)); }, clear: () => d.clear(), key: (i) => Array.from(d.keys())[i] ?? null, get length() { return d.size; } };
  }
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  g.btoa = (s) => { s = String(s); let o = ''; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); o += B64[a >> 2] + B64[((a & 3) << 4) | (b >> 4 || 0)] + (isNaN(b) ? '=' : B64[((b & 15) << 2) | (c >> 6 || 0)]) + (isNaN(c) ? '=' : B64[c & 63]); } return o; };
  g.atob = (s) => { s = String(s).replace(/=+$/, ''); let o = '', bits = 0, v = 0; for (const ch of s) { const i = B64.indexOf(ch); if (i < 0) continue; v = (v << 6) | i; bits += 6; if (bits >= 8) { bits -= 8; o += String.fromCharCode((v >> bits) & 255); } } return o; };
  g.structuredClone = (v) => JSON.parse(JSON.stringify(v));

  class URLSearchParams {
    constructor(init) {
      this._p = [];
      if (typeof init === 'string') { init.replace(/^\?/, '').split('&').filter(Boolean).forEach((kv) => { const i = kv.indexOf('='); const k = i < 0 ? kv : kv.slice(0, i); const v = i < 0 ? '' : kv.slice(i + 1); this._p.push([decodeURIComponent(k.replace(/\+/g, ' ')), decodeURIComponent(v.replace(/\+/g, ' '))]); }); }
      else if (init && typeof init === 'object') for (const k of Object.keys(init)) this._p.push([k, String(init[k])]);
    }
    get(k) { const e = this._p.find((x) => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this._p.filter((x) => x[0] === k).map((x) => x[1]); }
    has(k) { return this._p.some((x) => x[0] === k); }
    append(k, v) { this._p.push([k, String(v)]); }
    set(k, v) { const i = this._p.findIndex((x) => x[0] === k); if (i < 0) this._p.push([k, String(v)]); else { this._p[i][1] = String(v); this._p = this._p.filter((x, j) => x[0] !== k || j === i); } }
    delete(k) { this._p = this._p.filter((x) => x[0] !== k); }
    forEach(f) { this._p.forEach(([k, v]) => f(v, k, this)); }
    toString() { return this._p.map(([k, v]) => encodeURIComponent(k) + '=' + encodeURIComponent(v)).join('&'); }
    [Symbol.iterator]() { return this._p[Symbol.iterator](); }
  }
  class URL {
    constructor(u, base) {
      u = String(u);
      if (!/^[a-z][a-z0-9+.-]*:/i.test(u)) {
        if (!base) throw new TypeError('Invalid URL');
        const b = new URL(base);
        if (u.startsWith('//')) u = b.protocol + u;
        else if (u.startsWith('/')) u = b.origin + u;
        else if (u.startsWith('?')) u = b.origin + b.pathname + u;
        else if (u.startsWith('#')) u = b.origin + b.pathname + b.search + u;
        else u = b.origin + b.pathname.replace(/[^/]*$/, '') + u;
      }
      const m = u.match(/^([a-z][a-z0-9+.-]*:)(?:\/\/([^/?#]*))?([^?#]*)(\?[^#]*)?(#.*)?$/i);
      if (!m) throw new TypeError('Invalid URL');
      this.protocol = m[1].toLowerCase(); this.host = m[2] || ''; this.hostname = this.host.replace(/:\d+$/, '');
      const pm = this.host.match(/:(\d+)$/); this.port = pm ? pm[1] : '';
      this.pathname = m[3] || '/'; this.search = m[4] || ''; this.hash = m[5] || '';
      this.origin = this.protocol + '//' + this.host; this.searchParams = new URLSearchParams(this.search);
    }
    get href() { const s = this.searchParams.toString(); return this.origin + this.pathname + (s ? '?' + s : '') + this.hash; }
    toString() { return this.href; }
  }
  g.URL = URL; g.URLSearchParams = URLSearchParams;

  Object.assign(g, { EventTarget, Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, Node, Text, Comment, Element, HTMLElement: Element, HTMLDivElement: Element, HTMLInputElement: Element, HTMLAnchorElement: Element, HTMLImageElement: Element, Document, HTMLDocument: Document, document, DOMParser: class { parseFromString(s) { return document; } } });
  g.window = g.self = g.top = g.parent = g.frames = g;
  g.globalThis = g;
  g.addEventListener = EventTarget.prototype.addEventListener.bind(g);
  g.removeEventListener = EventTarget.prototype.removeEventListener.bind(g);
  g.dispatchEvent = EventTarget.prototype.dispatchEvent.bind(g);
})(globalThis);
