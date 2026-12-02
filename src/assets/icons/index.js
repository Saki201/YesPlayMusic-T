import SvgIcon from '@/components/SvgIcon.vue';

const svgModules = import.meta.glob('./*.svg', {
  query: '?raw',
  import: 'default',
  eager: true,
});

function injectSvgSprite() {
  if (typeof document === 'undefined') return;
  if (document.getElementById('__ypm_svg_sprite__')) return;

  const svgNS = 'http://www.w3.org/2000/svg';
  const sprite = document.createElementNS(svgNS, 'svg');
  sprite.id = '__ypm_svg_sprite__';
  sprite.setAttribute('aria-hidden', 'true');
  sprite.style.cssText =
    'position:absolute;width:0;height:0;overflow:hidden;pointer-events:none;';

  const parser = new DOMParser();
  for (const [filePath, raw] of Object.entries(svgModules)) {
    const name = filePath.replace(/^.*\/([^/]+)\.svg$/, '$1');
    const doc = parser.parseFromString(raw, 'image/svg+xml');
    const svgEl = doc.querySelector('svg');
    if (!svgEl) continue;

    const symbol = document.createElementNS(svgNS, 'symbol');
    symbol.setAttribute('id', `icon-${name}`);
    const viewBox = svgEl.getAttribute('viewBox');
    if (viewBox) {
      symbol.setAttribute('viewBox', viewBox);
    } else {
      const w = parseFloat(svgEl.getAttribute('width')) || 24;
      const h = parseFloat(svgEl.getAttribute('height')) || 24;
      symbol.setAttribute('viewBox', `0 0 ${w} ${h}`);
    }
    for (const child of Array.from(svgEl.childNodes)) {
      symbol.appendChild(document.importNode(child, true));
    }
    sprite.appendChild(symbol);
  }

  const mount = () => {
    if (document.body && !document.getElementById('__ypm_svg_sprite__')) {
      document.body.insertBefore(sprite, document.body.firstChild);
    }
  };
  if (document.body) mount();
  else document.addEventListener('DOMContentLoaded', mount, { once: true });
}

export function registerSvgIcons(app) {
  app.component('SvgIcon', SvgIcon);
  injectSvgSprite();
}
