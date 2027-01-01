(() => {
  const repository = 'mixailneAI/OzvyxBrowser';
  const list = document.getElementById('download-list');
  const fallback = document.getElementById('download-fallback');

  function element(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function formatSize(bytes) {
    if (!Number.isFinite(bytes) || bytes <= 0) return 'Размер уточняется';
    const units = ['Б', 'КБ', 'МБ', 'ГБ'];
    let value = bytes;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return `${value.toFixed(unit === 0 ? 0 : 1)} ${units[unit]}`;
  }

  function platformFor(fileName) {
    if (/\.exe$/i.test(fileName)) return { name: 'Windows', note: 'Установщик .exe' };
    if (/\.deb$/i.test(fileName)) return { name: 'Linux', note: 'Пакет .deb' };
    if (/\.pkg$/i.test(fileName)) return { name: 'macOS', note: 'Пакет .pkg' };
    return { name: 'Другое', note: 'Файл для скачивания' };
  }

  function downloadUrl(fileName) {
    return `https://github.com/${repository}/raw/refs/heads/main/installers/${encodeURIComponent(fileName)}`;
  }

  function makeCard(file) {
    const name = String(file.name || '');
    const platform = platformFor(name);
    const card = element('article', 'download-card');
    card.appendChild(element('span', 'download-platform', platform.name));
    card.appendChild(element('h3', '', platform.name === 'Другое' ? name : `${platform.name} Setup`));
    card.appendChild(element('p', '', platform.note));
    card.appendChild(element('span', 'download-meta', `${name} · ${formatSize(file.size)}`));
    const link = element('a', 'download-button', 'Скачать файл ↓');
    link.href = file.url || downloadUrl(name);
    link.target = '_blank';
    link.rel = 'noopener noreferrer';
    link.setAttribute('aria-label', `Скачать ${name}`);
    card.appendChild(link);
    return card;
  }

  function renderFallback() {
    list.replaceChildren();
    const systems = [
      { name: 'Windows', note: 'Установщик для Windows 10 и 11' },
      { name: 'Linux', note: 'Пакет для Debian и Ubuntu' },
      { name: 'macOS', note: 'Установщик для macOS' }
    ];
    systems.forEach((system) => {
      const card = element('article', 'download-card');
      card.appendChild(element('span', 'download-platform', system.name));
      card.appendChild(element('h3', '', `${system.name} Setup`));
      card.appendChild(element('p', '', system.note));
      card.appendChild(element('span', 'download-meta', 'Файл доступен в последнем релизе'));
      const link = element('a', 'download-button', 'Открыть релиз ↗');
      link.href = `https://github.com/${repository}/releases/latest`;
      link.target = '_blank';
      link.rel = 'noopener noreferrer';
      card.appendChild(link);
      list.appendChild(card);
    });
    if (fallback) fallback.hidden = false;
  }

  async function readManifest() {
    try {
      const response = await fetch('downloads.json', { cache: 'no-store' });
      if (!response.ok) return [];
      const data = await response.json();
      if (!Array.isArray(data)) return [];
      return data
        .filter((file) => file && typeof file.name === 'string' && /\.(exe|deb|pkg)$/i.test(file.name))
        .map((file) => ({
          name: file.name,
          size: Number(file.size) || 0,
          url: typeof file.url === 'string' ? file.url : downloadUrl(file.name)
        }));
    } catch (error) {
      return [];
    }
  }

  async function readGitHubInstallers() {
    try {
      const response = await fetch(`https://api.github.com/repos/${repository}/contents/installers?ref=main`, {
        headers: { Accept: 'application/vnd.github+json' }
      });
      if (!response.ok) return [];
      const data = await response.json();
      if (!Array.isArray(data)) return [];
      return data
        .filter((file) => file && typeof file.name === 'string' && /\.(exe|deb|pkg)$/i.test(file.name))
        .map((file) => ({
          name: file.name,
          size: Number(file.size) || 0,
          url: downloadUrl(file.name)
        }));
    } catch (error) {
      return [];
    }
  }

  async function loadDownloads() {
    let files = await readManifest();
    if (!files.length) files = await readGitHubInstallers();
    if (!files.length) {
      renderFallback();
      return;
    }
    list.replaceChildren();
    files.sort((a, b) => a.name.localeCompare(b.name)).forEach((file) => list.appendChild(makeCard(file)));
    if (fallback) fallback.hidden = true;
  }

  function initReveal() {
    const nodes = document.querySelectorAll('.reveal');
    const reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (reduced || !('IntersectionObserver' in window)) {
      nodes.forEach((node) => node.classList.add('is-visible'));
      return;
    }
    const observer = new IntersectionObserver((entries) => {
      entries.forEach((entry) => {
        if (entry.isIntersecting) {
          entry.target.classList.add('is-visible');
          observer.unobserve(entry.target);
        }
      });
    }, { threshold: 0.12 });
    nodes.forEach((node) => observer.observe(node));
  }

  initReveal();
  loadDownloads();
})();
