// The tabs to try: the one in front is awake, and the one that plays.
const tabs = [...document.querySelectorAll('.tabs button')];
for (const tab of tabs) tab.onclick = () => {
  for (const t of tabs) t.setAttribute('aria-pressed', t === tab);
  const awake = tabs.filter(t => t === tab || 'plays' in t.dataset).length;
  document.querySelector('.count').textContent = `${awake} awake, ${tabs.length - awake} asleep`;
};
const copy = document.querySelector('[data-copy]');
copy.onclick = async () => {
  try {
    await navigator.clipboard.writeText(copy.previousElementSibling.textContent);
    copy.textContent = 'Copied';
  } catch {
    getSelection().selectAllChildren(copy.previousElementSibling);
    copy.textContent = 'Selected';
  }
  setTimeout(() => { copy.textContent = 'Copy'; }, 1800);
};
