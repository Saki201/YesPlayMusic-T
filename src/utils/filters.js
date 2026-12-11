import locale from '@/locale';

const MONTHS_SHORT = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];
const MONTHS_FULL = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

export function formatTime(Milliseconds, format = 'HH:MM:SS') {
  if (!Milliseconds) return '';

  const totalSeconds = Math.trunc(Milliseconds / 1000);
  const hours = String(Math.trunc(totalSeconds / 3600) % 24);
  const mins = String(Math.trunc(totalSeconds / 60) % 60);
  const seconds = String(totalSeconds % 60).padStart(2, '0');

  if (format === 'HH:MM:SS') {
    return hours !== '0'
      ? `${hours}:${mins.padStart(2, '0')}:${seconds}`
      : `${mins}:${seconds}`;
  } else if (format === 'Human') {
    let hoursUnit, minitesUnit;
    switch (locale.locale) {
      case 'zh-CN':
        hoursUnit = '小时';
        minitesUnit = '分钟';
        break;
      case 'zh-TW':
        hoursUnit = '小時';
        minitesUnit = '分鐘';
        break;
      default:
        hoursUnit = 'hr';
        minitesUnit = 'min';
        break;
    }
    return hours !== '0'
      ? `${hours} ${hoursUnit} ${mins} ${minitesUnit}`
      : `${mins} ${minitesUnit}`;
  }
  return '';
}

export function formatDate(timestamp, format = 'MMM D, YYYY') {
  if (!timestamp) return '';
  const d = new Date(timestamp);
  if (Number.isNaN(d.getTime())) return '';
  const y = d.getFullYear();
  const m = d.getMonth();
  const day = d.getDate();
  if (locale.locale === 'zh-CN' || locale.locale === 'zh-TW') {
    const mm = String(m + 1).padStart(2, '0');
    const dd = String(day).padStart(2, '0');
    return `${y}年${mm}月${dd}日`;
  }
  if (format === 'MMMM D, YYYY') {
    return `${MONTHS_FULL[m]} ${day}, ${y}`;
  }
  return `${MONTHS_SHORT[m]} ${day}, ${y}`;
}

export function formatAlbumType(type, album) {
  if (!type) return '';
  if (type === 'EP/Single') {
    return album?.size === 1 ? 'Single' : 'EP';
  } else if (type === 'Single') {
    return 'Single';
  } else if (type === '专辑') {
    return 'Album';
  } else {
    return type;
  }
}

export function resizeImage(imgUrl, size = 512) {
  if (!imgUrl) return '';
  if (imgUrl.startsWith('/')) return imgUrl;
  let httpsImgUrl = imgUrl;
  if (imgUrl.slice(0, 5) !== 'https') {
    httpsImgUrl = 'https' + imgUrl.slice(4);
  }
  return `${httpsImgUrl}?param=${size}y${size}`;
}

export function formatPlayCount(count) {
  if (!count) return '';
  if (locale.locale === 'zh-CN') {
    if (count > 100000000) {
      return `${Math.floor((count / 100000000) * 100) / 100}亿`;
    }
    if (count > 100000) {
      return `${Math.floor((count / 10000) * 10) / 10}万`;
    }
    if (count > 10000) {
      return `${Math.floor((count / 10000) * 100) / 100}万`;
    }
    return count;
  } else if (locale.locale === 'zh-TW') {
    if (count > 100000000) {
      return `${Math.floor((count / 100000000) * 100) / 100}億`;
    }
    if (count > 100000) {
      return `${Math.floor((count / 10000) * 10) / 10}萬`;
    }
    if (count > 10000) {
      return `${Math.floor((count / 10000) * 100) / 100}萬`;
    }
    return count;
  } else {
    if (count > 10000000) {
      return `${Math.floor((count / 1000000) * 10) / 10}M`;
    }
    if (count > 1000000) {
      return `${Math.floor((count / 1000000) * 100) / 100}M`;
    }
    if (count > 1000) {
      return `${Math.floor((count / 1000) * 100) / 100}K`;
    }
    return count;
  }
}

export default {
  formatTime,
  formatDate,
  formatAlbumType,
  resizeImage,
  formatPlayCount,
};
