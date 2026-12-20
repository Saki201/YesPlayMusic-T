// 桌面模板只调整宿主已有部件的排布。槽位事件、播放状态及虚拟列表行高由宿主维护。
function trackTemplate(mode, rule) {
  const track = '.track-list .track';
  if (mode === 'actions-first') {
    rule(track + ' > .select-col', 'order:-2');
    rule(track + ' > .actions', 'order:-1; margin-right:10px');
  } else if (mode === 'cover-end') {
    rule(track + ' > .cover-box', 'order:1; margin:0 0 0 14px');
  } else if (mode === 'split') {
    const info = track + ' > .title-and-artist';
    rule(info, 'min-width:0');
    rule(
      info + ' > .container:has(.artist)',
      'width:100%; min-width:0; display:grid; grid-template-columns:minmax(0,3fr) minmax(0,2fr); align-items:center'
    );
    rule(info + ' .artist', 'margin:0 10px 0 0');
  }
}

function coverTemplate(mode, rule) {
  const item = '.cover-row > .item:not(.artist)';
  const caption = item + ' > .text';
  if (mode === 'caption-top') {
    rule(item, 'display:flex; flex-direction:column; justify-content:flex-end');
    rule(caption, 'order:-1; margin:0 0 8px');
  } else if (mode === 'overlay') {
    rule(item, 'position:relative; isolation:isolate; min-width:0');
    rule(
      item + ' .cover-container > img',
      'display:block; box-sizing:border-box'
    );
    rule(item + ' .cover-container > .shade', 'height:100%');
    rule(
      caption,
      'position:absolute; bottom:0; left:0; right:0; z-index:2; padding:30px 10px 10px; border-radius:0 0 12px 12px; background:linear-gradient(transparent, rgba(5,14,22,.86)); color:white; pointer-events:none'
    );
    rule(
      caption + ' :is(.title,.info)',
      'color:white; opacity:1; -webkit-line-clamp:1'
    );
    rule(caption + ' a', 'pointer-events:auto; color:inherit');
  } else if (mode === 'side') {
    rule(
      item,
      'display:grid; grid-template-columns:min(40%,88px) minmax(0,1fr); align-items:center; gap:12px'
    );
    rule(caption, 'min-width:0; margin:0');
  }
}

function buttonTemplate(mode, rule) {
  if (!mode) return;
  const button =
    ':is([data-theme-button="label"], .ext-action-btn:has(.ext-action-icon))';
  rule(button + ' > .svg-icon', 'margin:0 !important');
  if (mode === 'stacked') {
    rule(
      button,
      'flex-direction:column; height:auto; gap:4px; font-size:13px; line-height:16px'
    );
  } else if (mode === 'icon-end') {
    rule(button, 'flex-direction:row-reverse; gap:8px');
  } else if (mode === 'leading') {
    rule(button, 'flex-direction:row; justify-content:flex-start; gap:12px');
  }
}

function progressTemplate(mode, rule) {
  const bar = '.ext-progress:not(.is-compact)';
  if (mode === 'times-end') {
    rule(bar + ' > .ext-slider-wrap', 'order:-1');
    rule(
      bar + ' > .ext-time:first-child',
      'border-right:1px solid currentColor; padding-right:8px'
    );
  } else if (mode === 'times-above' || mode === 'times-below') {
    rule(bar, 'display:grid; grid-template-columns:1fr 1fr; row-gap:2px');
    rule(
      bar + ' > .ext-slider-wrap',
      'grid-column:1 / -1; grid-row:' + (mode === 'times-above' ? 2 : 1)
    );
    rule(bar + ' > .ext-time:first-child', 'justify-self:start');
    rule(bar + ' > .ext-time:last-child', 'justify-self:end');
  }
}

function dialogTemplate(mode, rule) {
  const modal = '.shade > .modal';
  if (mode === 'close-start') {
    rule(
      modal + ' > .header',
      'flex-direction:row-reverse; justify-content:flex-end; gap:14px'
    );
  } else if (mode === 'actions-top') {
    rule(modal + ' > .content', 'order:1');
    rule(modal + ' > .footer', 'margin:0 24px 18px; padding:0; border:0');
  } else if (mode === 'side') {
    rule(
      modal + ':has(> .footer)',
      'display:grid; grid-template-columns:minmax(0,1fr) minmax(96px,30%); grid-template-rows:auto minmax(0,1fr)'
    );
    rule(modal + ' > .header', 'grid-column:1 / -1');
    rule(
      modal + ' > .footer',
      'margin:0 16px 0 0; padding:0; border:0; gap:10px; flex-direction:column; justify-content:flex-start; overflow:auto'
    );
  }
}

export function compileComponentTemplates(tokens, root) {
  const rules = [];
  function rule(selector, declarations) {
    rules.push(root + ' :is(' + selector + ') { ' + declarations + ' }');
  }
  trackTemplate(tokens['template.track'], rule);
  coverTemplate(tokens['template.cover'], rule);
  buttonTemplate(tokens['template.button'], rule);
  progressTemplate(tokens['template.progress'], rule);
  dialogTemplate(tokens['template.dialog'], rule);
  return rules.join(String.fromCharCode(10));
}
