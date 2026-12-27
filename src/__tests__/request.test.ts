import { getEventListeners } from 'node:events';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { authRevision, doLogout, getCookie, routerPush, settings } = vi.hoisted(
  () => ({
    authRevision: { value: 0 },
    doLogout: vi.fn(),
    getCookie: vi.fn(() => undefined),
    routerPush: vi.fn(),
    settings: {} as Record<string, unknown>,
  })
);

vi.mock('@/router', () => ({
  default: { push: routerPush },
}));
vi.mock('@/store', () => ({
  default: { state: { settings } },
}));
vi.mock('@/utils/auth', () => ({
  authRevision,
  doLogout,
  getCookie,
}));

import request, { fetchWithTimeout } from '@/utils/request';
import { loginWithPhone, sendLoginCode, loginQrCodeCheck } from '@/api/auth';

function createAbortAwareFetch() {
  return vi.fn(
    (_url: string, init?: RequestInit) =>
      new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener(
          'abort',
          () => reject(init.signal?.reason),
          { once: true }
        );
      })
  );
}

beforeEach(() => {
  vi.useFakeTimers();
  authRevision.value = 0;
  doLogout.mockReset();
  getCookie.mockReset();
  routerPush.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('手机登录', () => {
  it('发码与登录使用各自的区号字段，验证码保留前导零且不进入 URL', async () => {
    const fetchMock = vi.fn(
      async (_url: string, _init: RequestInit) => new Response('{"code":200}')
    );
    vi.stubGlobal('fetch', fetchMock);
    const phone = '13800000000';
    const account = { phone, countrycode: '86' };
    await sendLoginCode(account);
    await loginWithPhone({ ...account, captcha: '001234' });
    const [send, login] = fetchMock.mock.calls;
    expect(send[0]).toContain('/captcha/sent');
    const path = new URL(login[0], 'http://localhost').pathname;
    expect(path).toBe(
      process.env.IS_TAURI ? '/api/login/cellphone/sms' : '/api/login/cellphone'
    );
    for (const [url, init] of [send, login]) {
      expect(url).not.toMatch(/phone=|captcha=|password=/);
      expect(init.method).toBe('POST');
    }
    expect(JSON.parse(send[1].body as string)).toEqual({ phone, ctcode: '86' });
    expect(JSON.parse(login[1].body as string)).toEqual({
      ...account,
      captcha: '001234',
    });
  });

  it('密码登录继续使用原接口且只发送密码摘要', async () => {
    const fetchMock = vi.fn(
      async (_url: string, _init: RequestInit) => new Response('{"code":200}')
    );
    vi.stubGlobal('fetch', fetchMock);
    const data = {
      phone: '12345678',
      countrycode: '852',
      md5_password: 'hash',
    };
    await loginWithPhone(data);
    const [url, init] = fetchMock.mock.calls[0];
    expect(new URL(url, 'http://localhost').pathname).toBe(
      '/api/login/cellphone'
    );
    expect(JSON.parse(init.body as string)).toEqual(data);
  });

  it('离开扫码方式时取消在途查询和超时任务', async () => {
    vi.stubGlobal('fetch', createAbortAwareFetch());
    const mode = new AbortController();
    const pending = loginQrCodeCheck('test-only', mode.signal);
    mode.abort();
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('fetchWithTimeout', () => {
  it('返回原始 Response 并在请求结束后清理超时定时器', async () => {
    const expected = new Response('{"ok":true}', { status: 200 });
    const external = new AbortController();
    const fetchMock = vi.fn(
      async (_url: string, _init: RequestInit) => expected
    );
    vi.stubGlobal('fetch', fetchMock);

    const response = await fetchWithTimeout(
      '/ping',
      { method: 'GET', signal: external.signal },
      500
    );

    expect(response).toBe(expected);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);

    const passedSignal = fetchMock.mock.calls[0][1]?.signal as AbortSignal;
    vi.advanceTimersByTime(1000);
    expect(passedSignal.aborted).toBe(false);
    // 现代运行时借助 AbortSignal.any，响应头返回后外部取消仍可传播给下游流
    external.abort(new Error('late-cancel'));
    expect(passedSignal.aborted).toBe(true);
  });

  it('不覆盖调用方 AbortSignal，外部取消时传播原因且不泄漏定时器', async () => {
    const external = new AbortController();
    const reason = new Error('caller-cancelled');
    const fetchMock = createAbortAwareFetch();
    vi.stubGlobal('fetch', fetchMock);

    const options = { method: 'POST', signal: external.signal };
    const pending = fetchWithTimeout('/submit', options, 5000);
    const passedSignal = fetchMock.mock.calls[0][1]?.signal as AbortSignal;

    expect(passedSignal).toBeDefined();
    expect(passedSignal.aborted).toBe(false);

    external.abort(reason);
    await expect(pending).rejects.toBe(reason);
    expect(passedSignal.aborted).toBe(true);
    expect(passedSignal.reason).toBe(reason);
    expect(options.signal).toBe(external.signal);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('兼容字符串超时，信号初始化失败也不会遗留定时器', async () => {
    vi.stubGlobal('fetch', createAbortAwareFetch());
    const pending = request({ baseURL: '', url: '/slow', timeout: '200' });
    vi.advanceTimersByTime(200);
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    await expect(fetchWithTimeout('/bad', { signal: {} })).rejects.toThrow();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('传入已取消的 signal 时不发起 fetch 且不挂起定时器', async () => {
    const external = new AbortController();
    const reason = new Error('already-aborted');
    external.abort(reason);
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await expect(
      fetchWithTimeout('/skip', { signal: external.signal }, 5000)
    ).rejects.toBe(reason);
    expect(fetchMock).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('超时触发时中止底层请求且不影响调用方 signal', async () => {
    const external = new AbortController();
    const fetchMock = createAbortAwareFetch();
    vi.stubGlobal('fetch', fetchMock);

    const pending = fetchWithTimeout('/slow', { signal: external.signal }, 200);
    const passedSignal = fetchMock.mock.calls[0][1]?.signal as AbortSignal;

    vi.advanceTimersByTime(200);
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    expect(passedSignal.aborted).toBe(true);
    expect(external.signal.aborted).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('在不支持 AbortSignal.any 时通过监听器联动并在结束后移除监听器', async () => {
    vi.stubGlobal('AbortSignal', undefined);
    const external = new AbortController();
    const addSpy = vi.spyOn(external.signal, 'addEventListener');
    const removeSpy = vi.spyOn(external.signal, 'removeEventListener');
    const fetchMock = vi.fn(async () => new Response('ok'));
    vi.stubGlobal('fetch', fetchMock);

    await fetchWithTimeout('/fallback', { signal: external.signal }, 500);
    expect(addSpy).toHaveBeenCalledTimes(1);
    expect(removeSpy).toHaveBeenCalledTimes(1);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);

    const cancelReason = new Error('fallback-cancel');
    const pendingFetch = createAbortAwareFetch();
    vi.stubGlobal('fetch', pendingFetch);
    const pending = fetchWithTimeout(
      '/fallback-abort',
      { signal: external.signal },
      500
    );
    external.abort(cancelReason);
    await expect(pending).rejects.toBe(cancelReason);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('timeout=0 时不创建定时器但透传外部 AbortSignal', async () => {
    const external = new AbortController();
    const reason = new Error('no-timeout-cancel');
    const fetchMock = createAbortAwareFetch();
    vi.stubGlobal('fetch', fetchMock);

    const pending = fetchWithTimeout('/stream', { signal: external.signal }, 0);
    expect(vi.getTimerCount()).toBe(0);
    expect(fetchMock.mock.calls[0][1]?.signal).toBe(external.signal);

    vi.advanceTimersByTime(60_000);
    expect(external.signal.aborted).toBe(false);

    external.abort(reason);
    await expect(pending).rejects.toBe(reason);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('fetch 在取消后迟到 resolve 时取消其响应体且不返回', async () => {
    let resolveFetch!: (value: Response) => void;
    const cancel = vi.fn(() => Promise.resolve());
    const lateResponse = {
      ok: true,
      body: { locked: false, cancel },
    } as unknown as Response;
    vi.stubGlobal(
      'fetch',
      vi.fn(
        () =>
          new Promise<Response>(resolve => {
            resolveFetch = resolve;
          })
      )
    );

    const external = new AbortController();
    const reason = new Error('abort-before-late-resolve');
    const pending = fetchWithTimeout('/race', { signal: external.signal }, 500);
    external.abort(reason);
    await expect(pending).rejects.toBe(reason);

    resolveFetch(lateResponse);
    await Promise.resolve();
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('request', () => {
  it('正常解析 JSON 响应并清理所有定时器与监听器', async () => {
    const external = new AbortController();
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify({ code: 200, ok: true })))
    );

    const data = await request({
      baseURL: '',
      url: '/ok',
      signal: external.signal,
      timeout: 1000,
    });

    expect(data).toEqual({ code: 200, ok: true });
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('透传 config.signal，在等待响应头阶段支持外部取消与预取消', async () => {
    const external = new AbortController();
    const reason = new Error('request-cancelled');
    const fetchMock = createAbortAwareFetch();
    vi.stubGlobal('fetch', fetchMock);

    const pending = request({
      baseURL: '',
      url: '/pending',
      signal: external.signal,
      timeout: 3000,
    });
    const passedSignal = fetchMock.mock.calls[0][1]?.signal as AbortSignal;
    external.abort(reason);

    await expect(pending).rejects.toBe(reason);
    expect(passedSignal.aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);

    await expect(
      request({
        baseURL: '',
        url: '/already-cancelled',
        signal: external.signal,
        timeout: 3000,
      })
    ).rejects.toBe(reason);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('超时覆盖响应头之后的响应体读取，且共享总超时预算', async () => {
    let resolveFetch!: (value: Response) => void;
    let rejectText!: (err: unknown) => void;
    const cancel = vi.fn(() => Promise.resolve());
    const response = {
      ok: true,
      status: 200,
      body: { locked: false, cancel },
      text: vi.fn(
        () =>
          new Promise<string>((_resolve, reject) => {
            rejectText = reject;
          })
      ),
    } as unknown as Response;

    const fetchMock = vi.fn(
      (_url: string, _init: RequestInit) =>
        new Promise<Response>(resolve => {
          resolveFetch = resolve;
        })
    );
    vi.stubGlobal('fetch', fetchMock);

    const pending = request({
      baseURL: '',
      url: '/slow-body',
      timeout: 100,
    });
    const passedSignal = fetchMock.mock.calls[0][1]?.signal as AbortSignal;

    // 60ms 后返回响应头，剩余预算应为 40ms
    await vi.advanceTimersByTimeAsync(60);
    resolveFetch(response);
    await vi.advanceTimersByTimeAsync(0);
    expect(response.text).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(1);

    await vi.advanceTimersByTimeAsync(39);
    expect(passedSignal.aborted).toBe(false);

    vi.advanceTimersByTime(1);
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    expect(passedSignal.aborted).toBe(true);
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);

    // 底层 text() 后续迟到 reject 不应引发未处理拒绝
    rejectText(new Error('late-text-error'));
    await Promise.resolve();
  });

  it('响应体读取期间支持外部 signal 取消并处理悬挂的 ReadableStream', async () => {
    const external = new AbortController();
    const reason = '';
    const streamResponse = new Response(
      new ReadableStream({
        start() {},
      })
    );
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => streamResponse)
    );

    const pending = request({
      baseURL: '',
      url: '/hanging-stream',
      signal: external.signal,
      timeout: 5000,
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(streamResponse.bodyUsed).toBe(true);

    external.abort(reason);
    await expect(pending).rejects.toBe(reason);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('无 AbortSignal.any 时，读正文超时后仍移除外部 signal 监听器', async () => {
    vi.stubGlobal('AbortSignal', undefined);
    const external = new AbortController();
    const cancel = vi.fn(() => Promise.resolve());
    const response = {
      ok: true,
      status: 200,
      body: { locked: false, cancel },
      text: vi.fn(() => new Promise<string>(() => {})),
    } as unknown as Response;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => response)
    );

    const pending = request({
      baseURL: '',
      url: '/fallback-body-timeout',
      signal: external.signal,
      timeout: 150,
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(response.text).toHaveBeenCalledTimes(1);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(1);

    vi.advanceTimersByTime(150);
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('timeout=0 时仍支持在响应体读取阶段通过外部 signal 取消', async () => {
    const external = new AbortController();
    const reason = new Error('cancel-body-without-timeout');
    const cancel = vi.fn(() => Promise.resolve());
    const response = {
      ok: true,
      status: 200,
      body: { locked: false, cancel },
      text: vi.fn(() => new Promise<string>(() => {})),
    } as unknown as Response;
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => response)
    );

    const pending = request({
      baseURL: '',
      url: '/infinite-body',
      signal: external.signal,
      timeout: 0,
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(response.text).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);

    await vi.advanceTimersByTimeAsync(120_000);
    expect(cancel).not.toHaveBeenCalled();

    external.abort(reason);
    await expect(pending).rejects.toBe(reason);
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);
  });

  it('读正文抛出非取消错误与 timeout=Infinity 时保持原错且不挂起定时器', async () => {
    const external = new AbortController();
    const bodyErr = new TypeError('terminated');
    vi.stubGlobal(
      'fetch',
      vi.fn(
        async () =>
          ({
            ok: true,
            status: 200,
            text: () => Promise.reject(bodyErr),
          }) as unknown as Response
      )
    );

    await expect(
      request({
        baseURL: '',
        url: '/body-error',
        signal: external.signal,
        timeout: 1000,
      })
    ).rejects.toBe(bodyErr);
    expect(vi.getTimerCount()).toBe(0);
    expect(getEventListeners(external.signal, 'abort')).toHaveLength(0);

    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('plain-text'))
    );
    const pending = request({
      baseURL: '',
      url: '/infinity-timeout',
      timeout: Infinity,
    });
    expect(vi.getTimerCount()).toBe(0);
    expect(await pending).toBe('plain-text');
  });

  it('保留既有非 2xx 错误结构及 301 登录过期处理', async () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    vi.stubGlobal(
      'fetch',
      vi.fn(
        async () =>
          new Response(JSON.stringify({ code: 301, msg: '需要登录' }), {
            status: 301,
            statusText: 'Moved Permanently',
          })
      )
    );

    await expect(
      request({ baseURL: '', url: '/private', timeout: 1000 })
    ).rejects.toMatchObject({
      message: 'Request failed with status code 301',
      response: {
        status: 301,
        statusText: 'Moved Permanently',
        data: { code: 301, msg: '需要登录' },
      },
    });
    expect(doLogout).toHaveBeenCalledTimes(1);
    expect(routerPush).toHaveBeenCalledWith({ name: 'login' });
    expect(warnSpy).toHaveBeenCalledTimes(1);

    // 等待 handlingAuthExpired 的 2000ms 冷却复位，不留挂起定时器
    vi.advanceTimersByTime(2000);
    expect(vi.getTimerCount()).toBe(0);
  });
});
