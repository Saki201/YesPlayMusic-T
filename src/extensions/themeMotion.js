// 所有时长和曲线在主题协议中验证。只在有动效的范围内注册动画。
const entrances = {
  fade: 'opacity: 0',
  rise: 'opacity: 0; translate: 0 12px',
  slide: 'opacity: 0; translate: 16px 0',
  zoom: 'opacity: 0; scale: 0.975',
  focus: 'opacity: 0.45; scale: 0.96',
};
const hoverStyles = {
  lift: 'translate: 0 -4px',
  glow: 'box-shadow: 0 0 0 3px var(--color-primary-bg), 0 8px 24px var(--color-primary-bg)',
  scale: 'scale: 1.025',
};

export function compileMotion(root, motion) {
  if (!motion) return '';
  const duration = motion.duration || '260ms';
  const curve = motion.curve
    ? 'cubic-bezier(' + motion.curve + ')'
    : 'ease-out';
  const lyricCurve = motion.lyricCurve
    ? 'cubic-bezier(' + motion.lyricCurve + ')'
    : curve;
  const rules = [];
  function enter(selector, effect, easing) {
    if (!effect) return;
    const name = 'ypm-enter-' + effect;
    if (effect === 'none') {
      rules.push(root + ' :is(' + selector + '){ animation:none !important }');
      return;
    }
    rules.push(
      '@keyframes ' + name + ' { from { ' + entrances[effect] + ' } }'
    );
    rules.push(
      root +
        ' :is(' +
        selector +
        ') {animation: ' +
        name +
        ' ' +
        duration +
        ' ' +
        easing +
        '}'
    );
  }
  enter(
    '.primary-tab-pane.is-active > :first-child, .secondary-route-pane.is-active > :first-child, .ext-shell-page .ext-shell-body > .ext-container > .ext-var-focus, .ext-shell-page .ext-shell-body > .ext-container > .ext-var-duet',
    motion.page,
    curve
  );
  enter(
    '.ext-lyric-line.is-active .ext-lyric-main, .lyrics-container .line.highlight .content',
    motion.lyrics,
    lyricCurve
  );
  if (motion.hover) {
    const target =
      root +
      ' :is(.cover-row > .item, .theme-dock a, .button-icon, .ext-action-btn, .ext-play-btn)';
    const transition = ['translate', 'box-shadow', 'scale']
      .map(prop => [prop, duration, curve].join(' '))
      .join(',');
    const styles =
      motion.hover === 'none'
        ? 'transition:none !important; transform:none !important'
        : 'transition:' + transition;
    rules.push(
      '@media (hover:hover){' +
        target +
        '{' +
        styles +
        '}' +
        target +
        ':hover{' +
        (hoverStyles[motion.hover] || 'translate:none; scale:none') +
        '}}'
    );
  }
  return (
    '@media (prefers-reduced-motion:no-preference){' + rules.join(' ') + '}'
  );
}
