function installViewerSnapshots(tool, capture, restore) {
  const opener = document.getElementById('snapshots-open');
  const panel = document.getElementById('snapshot-panel');
  const form = document.getElementById('snapshot-form');
  const name = document.getElementById('snapshot-name');
  const save = form.querySelector('button[type=submit]');
  const results = document.getElementById('snapshot-results');
  const status = document.getElementById('snapshot-status');
  if (!['localhost', '127.0.0.1'].includes(location.hostname) || !crypto.randomUUID) {
    opener.hidden = true;
    return;
  }

  const endpoint = '/api/viewer-snapshots';
  const tab = crypto.randomUUID();
  let lastInteraction = Date.now();
  let lastPublish = 0;
  let previous = '';
  let publishing = false;
  let retired = false;
  let busy = false;

  async function request(path = endpoint, options) {
    const response = await fetch(path, { cache: 'no-store', ...options });
    const value = await response.json();
    if (!response.ok) throw Error(value.error ?? 'Viewer snapshot request failed.');
    return value;
  }

  function write(action, id, details = {}, keepalive = false) {
    return request(endpoint, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ action, id, ...details }),
      keepalive
    });
  }

  function button(label, action) {
    const item = document.createElement('button');
    item.type = 'button';
    item.textContent = label;
    item.addEventListener('click', () => run(action));
    return item;
  }

  async function run(action) {
    if (busy) return;
    busy = true;
    save.disabled = true;
    status.textContent = '';
    try {
      await action();
    } catch (error) {
      status.textContent = error.message;
    } finally {
      busy = false;
      save.disabled = false;
    }
  }

  async function copy(snapshot) {
    const reference = tool + ' snapshot ' + snapshot.name + ' [' + snapshot.id + ']';
    try {
      await navigator.clipboard.writeText(reference);
      status.textContent = 'Reference copied.';
    } catch {
      const field = document.createElement('input');
      field.readOnly = true;
      field.value = reference;
      field.setAttribute('aria-label', 'Snapshot reference');
      status.replaceChildren(field);
      field.select();
    }
  }

  async function redraw() {
    const snapshots = await request();
    results.replaceChildren();
    if (snapshots.length === 0) {
      results.textContent = 'No snapshots yet.';
      return;
    }

    for (const snapshot of snapshots) {
      const row = document.createElement('div');
      row.className = 'snapshot-row';
      const title = document.createElement('span');
      title.textContent = snapshot.name;
      title.title = snapshot.session;
      row.append(title, button('Restore', async () => {
        const capture = await request(endpoint + '?id=' + encodeURIComponent(snapshot.id));
        await restore(capture.context);
        status.textContent = capture.stale
          ? 'Restored available state from an older revision.'
          : 'Snapshot restored.';
        void publish();
      }), button('Copy reference', () => copy(snapshot)), button('Delete', async () => {
        await write('delete', snapshot.id);
        await redraw();
      }));
      results.append(row);
    }
  }

  async function publish() {
    const state = capture();
    if (!state || publishing || retired) return;
    const context = { ...state, last_interaction_unix_ms: lastInteraction };
    const encoded = JSON.stringify(context);
    if (encoded === previous && Date.now() - lastPublish < 30000) return;
    publishing = true;
    try {
      await write('publish', tab, { context });
      previous = encoded;
      lastPublish = Date.now();
      if (retired) await write('retire', tab, {}, true);
    } catch {
      // Another timer tick will retry when the viewer is available.
    } finally {
      publishing = false;
    }
  }

  function open() {
    if (panel.open) return;
    results.textContent = 'Loading snapshots...';
    panel.showModal();
    run(redraw);
  }

  opener.addEventListener('click', open);
  const query = new URLSearchParams(location.search);
  if (query.get('view_snapshots') === '1') open();
  form.addEventListener('submit', event => {
    event.preventDefault();
    run(async () => {
      const context = capture();
      if (!context) throw Error('Open a workspace before taking a snapshot.');
      await write('save', crypto.randomUUID(), { name: name.value, context });
      name.value = '';
      await redraw();
      status.textContent = 'Snapshot saved.';
    });
  });
  for (const event of ['pointerdown', 'keydown', 'wheel']) {
    addEventListener(event, () => { lastInteraction = Date.now(); }, { passive: true });
  }
  setInterval(publish, 1000);
  addEventListener('pagehide', () => {
    retired = true;
    if (!publishing) void write('retire', tab, {}, true).catch(() => {});
  });
  addEventListener('pageshow', () => {
    retired = false;
    previous = '';
    void publish();
  });
}
