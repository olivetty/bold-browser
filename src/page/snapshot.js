// What the page shows now, as HTML for lector's converter: the elements a person can see, with their real style,
// open shadow roots and same-origin frames included, and data-ref on each one that can be acted on.
// Runs in a world of its own, so the page sees neither this script nor the numbers, which stay with their elements.
(() => {
  const g = globalThis;
  g.lector ??= { next: 1, refs: new WeakMap(), elements: new Map() };
  const seen = g.lector;
  const skip = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'SVG', 'CANVAS', 'OBJECT', 'EMBED', 'VIDEO', 'AUDIO', 'HEAD', 'LINK', 'META']);
  const empty = new Set(['BR', 'HR', 'IMG', 'INPUT', 'WBR']);
  const keep = ['href', 'alt', 'type', 'name', 'placeholder', 'aria-label', 'title', 'role', 'start', 'hreflang', 'open', 'disabled'];
  const roles = new Set(['button', 'link', 'tab', 'menuitem', 'switch', 'checkbox', 'radio', 'option', 'textbox', 'searchbox', 'combobox']);
  const escape = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
  let hidden = 0;
  const out = [];

  function ref(e) {
    let n = seen.refs.get(e);
    if (!n) { n = seen.next++; seen.refs.set(e, n); }
    seen.elements.set(n, new WeakRef(e));
    return n;
  }
  function label(e) {
    const by = e.getAttribute('aria-labelledby');
    const named = by && by.split(/\s+/).map(id => e.getRootNode().getElementById?.(id)?.textContent || '').join(' ').trim();
    return e.getAttribute('aria-label') || named || [...(e.labels || [])].map(l => l.innerText).join(' ').trim() || '';
  }
  function gone(e, style) {
    if (style.display === 'none' || style.opacity === '0') return true;
    if (style.position !== 'absolute' && style.position !== 'fixed') return false;
    const box = e.getBoundingClientRect();
    return box.width <= 1 && box.height <= 1 && style.overflow !== 'visible';
  }
  // Over the page and asking for an answer: a dialog, or a notice about cookies.
  function over(e, style) {
    const role = e.getAttribute('role');
    if (e.tagName === 'DIALOG' || role === 'dialog' || role === 'alertdialog' || e.getAttribute('aria-modal') === 'true') return e.getClientRects().length > 0;
    return style.position === 'fixed' && /cookie|consent|gdpr/i.test(e.innerText || '');
  }
  // A counter that rolls: columns of digits behind a window one line high. What a person reads is what is in the window.
  function reel(e, style) {
    const box = e.getBoundingClientRect();
    if (!/hidden|clip/.test(style.overflowY) || box.height > 60 || box.height < 1 || e.textContent.length > 2000) return null;
    const cells = [...e.querySelectorAll('*')].filter(c => !c.childElementCount && c.textContent);
    if (cells.length < 10 || cells.some(c => c.textContent.trim().length > 2)) return null;
    const inside = cells.filter(c => { const r = c.getBoundingClientRect(), middle = r.y + r.height / 2; return r.width > 0 && middle > box.y && middle < box.bottom; });
    return inside.length < cells.length / 2 ? inside.map(c => c.textContent.trim()).join('') : null;
  }
  function clock(s) {
    s = Math.floor(s);
    const two = n => String(n).padStart(2, '0');
    return (s >= 3600 ? Math.floor(s / 3600) + ':' + two(Math.floor(s / 60) % 60) : Math.floor(s / 60)) + ':' + two(s % 60);
  }
  // What plays, and where it is: its own buttons are often hidden until the mouse moves.
  function media(e, style) {
    const box = e.getBoundingClientRect();
    if (!e.duration || style.visibility !== 'visible' || (e.tagName === 'VIDEO' ? box.width < 120 : e.paused && !e.currentTime)) return;
    const at = e.duration === Infinity ? 'live' : `${clock(e.currentTime)} of ${clock(e.duration)}`;
    out.push(`<p>[${e.tagName.toLowerCase()}: ${e.ended ? 'ended' : e.paused ? 'paused' : 'playing'}, ${at}${e.muted ? ', muted' : ''}]</p>`);
  }
  function walk(node, shown) {
    if (node.nodeType === 3) { if (shown) out.push(escape(node.data)); return; }
    if (node.nodeType === 11) { for (const c of node.childNodes) walk(c, shown); return; }
    if (node.nodeType !== 1) return;
    const style = getComputedStyle(node), tag = node.tagName.toUpperCase();
    if (tag === 'AUDIO' || tag === 'VIDEO' && !gone(node, style)) media(node, style);
    if (skip.has(tag)) return;
    if (gone(node, style)) { hidden++; return; }
    const visible = style.visibility === 'visible';
    // Text can be sized to nothing on a button that shows a picture.
    shown = visible && style.fontSize !== '0px';
    const rolled = shown && reel(node, style);
    if (typeof rolled === 'string') { out.push(escape(rolled)); return; }
    if (tag === 'IFRAME' || tag === 'FRAME') {
      let inner = null;
      try { inner = node.contentDocument?.body; } catch {}
      if (inner && shown) { out.push('<div>'); walk(inner, true); out.push('</div>'); }
      return;
    }
    const field = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || node.isContentEditable && !node.parentElement?.isContentEditable;
    const role = node.getAttribute('role');
    const acts = tag === 'A' || tag === 'BUTTON' || tag === 'SUMMARY' || field || roles.has(role) || node.hasAttribute('onclick');
    // Hidden, though what is in it may be shown: it has no name to read and nothing to press.
    if (!visible && (acts || empty.has(tag))) { hidden++; for (const c of node.childNodes) walk(c, false); return; }
    let name = tag.toLowerCase();
    if (name === 'body') name = 'div';
    let attributes = '';
    if (visible) for (const a of keep) if (node.hasAttribute(a)) attributes += ` ${a}="${escape(node.getAttribute(a))}"`;
    if (acts) attributes += ` data-ref="${ref(node)}"`;
    if (field && tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT' && !role) attributes += ' role="textbox"';
    if (shown && over(node, style)) attributes += ' data-over=""';
    if (field) {
      const text = label(node);
      if (text) attributes += ` data-label="${escape(text)}"`;
      if (tag === 'INPUT' || tag === 'TEXTAREA') attributes += ` value="${node.type === 'password' && node.value ? '•••' : escape(node.value)}"`;
      if (node.checked) attributes += ' checked=""';
    }
    if (node.getAttribute('aria-checked') === 'true') attributes += ' checked=""';
    if (node.getAttribute('aria-selected') === 'true') attributes += ' data-on=""';
    out.push(`<${name}${attributes}>`);
    if (empty.has(tag)) return;
    if (tag === 'SELECT') {
      for (const o of node.options) out.push(`<option${o.selected ? ' selected=""' : ''}>${escape(o.label)}</option>`);
    } else if (tag !== 'TEXTAREA') {
      if (node.shadowRoot) walk(node.shadowRoot, shown);
      else if (tag === 'SLOT' && node.assignedNodes().length) for (const c of node.assignedNodes()) walk(c, shown);
      else for (const c of node.childNodes) walk(c, shown);
    }
    out.push(`</${name}>`);
  }
  if (document.body) walk(document.body, true);
  return { html: out.join(''), title: document.title, url: document.baseURI.startsWith('http') ? document.baseURI : location.href, at: location.href, hidden };
})()
