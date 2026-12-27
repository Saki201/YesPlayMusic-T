import request, { usesEmbeddedApi } from '@/utils/request';

// 发码接口使用 ctcode，登录接口使用 countrycode。凭据只放在 POST 请求体。
export function sendLoginCode({ countrycode, phone }, signal) {
  return request({
    url: '/captcha/sent',
    method: 'post',
    data: { ctcode: countrycode, phone },
    signal,
  });
}

export function loginWithPhone(data, signal) {
  return request({
    url:
      usesEmbeddedApi && data.captcha
        ? '/login/cellphone/sms'
        : '/login/cellphone',
    method: 'post',
    data,
    signal,
  });
}

export function loginWithEmail(data, signal) {
  return request({
    url: '/login',
    method: 'post',
    data,
    signal,
  });
}

/**
 * 二维码key生成接口
 */
export function loginQrCodeKey(signal) {
  return request({
    url: '/login/qr/key',
    signal,
    method: 'get',
    params: {
      timestamp: new Date().getTime(),
    },
  });
}

/**
 * 二维码生成接口
 * 说明: 调用此接口传入上一个接口生成的key可生成二维码图片的base64和二维码信息,
 * 可使用base64展示图片,或者使用二维码信息内容自行使用第三方二维码生产库渲染二维码
 * @param {Object} params
 * @param {string} params.key
 * @param {string=} params.qrimg 传入后会额外返回二维码图片base64编码
 */
export function loginQrCodeCreate(params) {
  return request({
    url: '/login/qr/create',
    method: 'get',
    params: {
      ...params,
      timestamp: new Date().getTime(),
    },
  });
}

/**
 * 二维码检测扫码状态接口
 * 说明: 轮询此接口可获取二维码扫码状态,800为二维码过期,801为等待扫码,802为待确认,803为授权登录成功(803状态码下会返回cookies)
 * @param {string} key
 */
export function loginQrCodeCheck(key, signal) {
  return request({
    url: '/login/qr/check',
    signal,
    method: 'get',
    params: {
      key,
      timestamp: new Date().getTime(),
    },
  });
}

/**
 * 刷新登录
 * 说明 : 调用此接口 , 可刷新登录状态
 * - 调用例子 : /login/refresh
 */
export function refreshCookie() {
  return request({
    url: '/login/refresh',
    method: 'post',
  });
}

/**
 * 退出登录
 * 说明 : 调用此接口 , 可退出登录
 */
export function logout() {
  return request({
    url: '/logout',
    method: 'post',
  });
}
