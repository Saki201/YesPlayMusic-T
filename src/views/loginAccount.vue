<template>
  <div class="login">
    <div class="login-container account-login">
      <InterfaceLayout name="page.loginAccount">
        <template #branding>
          <div class="section-1">
            <img src="/img/logos/netease-music.png" />
          </div>
        </template>
        <template #title>
          <div class="title">{{ $t('login.loginText') }}</div>
        </template>
        <template #credentials>
          <div class="section-2">
            <div v-show="mode === 'phone' || mode === 'sms'" class="input-box">
              <div
                class="container"
                :class="{
                  active: ['phone', 'countryCode'].includes(inputFocus),
                }"
              >
                <svg-icon icon-class="mobile" />
                <div class="inputs">
                  <input
                    id="countryCode"
                    v-model="countryCode"
                    type="tel"
                    autocomplete="tel-country-code"
                    :aria-label="$t('login.countryCode')"
                    :placeholder="
                      inputFocus === 'countryCode'
                        ? ''
                        : $t('login.countryCode')
                    "
                    @focus="inputFocus = 'countryCode'"
                    @blur="inputFocus = ''"
                    @keyup.enter="login"
                  />
                  <input
                    id="phoneNumber"
                    v-model="phoneNumber"
                    type="tel"
                    autocomplete="tel-national"
                    :aria-label="$t('login.phone')"
                    :placeholder="
                      inputFocus === 'phone' ? '' : $t('login.phone')
                    "
                    @focus="inputFocus = 'phone'"
                    @blur="inputFocus = ''"
                    @keyup.enter="login"
                  />
                </div>
              </div>
            </div>

            <div v-show="mode === 'email'" class="input-box">
              <div
                class="container"
                :class="{ active: inputFocus === 'email' }"
              >
                <svg-icon icon-class="mail" />
                <div class="inputs">
                  <input
                    id="email"
                    v-model="email"
                    type="email"
                    autocomplete="username"
                    :aria-label="$t('login.email')"
                    :placeholder="
                      inputFocus === 'email' ? '' : $t('login.email')
                    "
                    @focus="inputFocus = 'email'"
                    @blur="inputFocus = ''"
                    @keyup.enter="login"
                  />
                </div>
              </div>
            </div>
            <div v-if="mode === 'sms'" class="input-box">
              <div class="container" :class="{ active: inputFocus === 'sms' }">
                <svg-icon icon-class="lock" />
                <div class="inputs">
                  <input
                    id="smsCode"
                    v-model.trim="smsCode"
                    inputmode="numeric"
                    autocomplete="one-time-code"
                    :aria-label="$t('login.smsCode')"
                    :placeholder="$t('login.smsCode')"
                    @focus="inputFocus = 'sms'"
                    @blur="inputFocus = ''"
                    @keyup.enter="login"
                  />
                  <button
                    class="send-code"
                    :disabled="sending || processing || cooldown > 0"
                    @click="sendCode"
                  >
                    {{ cooldown ? cooldown + ' s' : $t('login.sendCode') }}
                  </button>
                </div>
              </div>
            </div>
            <div v-else-if="mode !== 'qrCode'" class="input-box">
              <div
                class="container"
                :class="{ active: inputFocus === 'password' }"
              >
                <svg-icon icon-class="lock" />
                <div class="inputs">
                  <input
                    id="password"
                    v-model="password"
                    type="password"
                    autocomplete="current-password"
                    :aria-label="$t('login.password')"
                    :placeholder="
                      inputFocus === 'password' ? '' : $t('login.password')
                    "
                    @focus="inputFocus = 'password'"
                    @blur="inputFocus = ''"
                    @keyup.enter="login"
                  />
                </div>
              </div>
            </div>

            <div v-if="mode === 'qrCode'">
              <div v-show="qrCodeSvg" class="qr-code-container">
                <img :src="qrCodeSvg" loading="lazy" />
              </div>
              <div class="qr-code-info">
                {{ qrCodeInformation }}
              </div>
            </div>
          </div>
          <div v-show="mode !== 'qrCode'" class="confirm">
            <button v-show="!processing" :disabled="sending" @click="login">
              {{ $t('login.login') }}
            </button>
            <button v-show="processing" class="loading" disabled>
              <span></span>
              <span></span>
              <span></span>
            </button>
          </div>
          <div v-if="error" class="login-error" role="alert">{{ error }}</div>
        </template>
        <template #methods>
          <div v-if="isMobile" class="other-login">
            <button
              v-for="method in alternatives"
              :key="method"
              :disabled="processing || sending"
              @click="changeMode(method)"
            >
              {{ $t('login.methods.' + method) }}
            </button>
          </div>
          <div v-else class="other-login">
            <a v-show="mode !== 'email'" @click="changeMode('email')">{{
              $t('login.loginWithEmail')
            }}</a>
            <span v-show="mode === 'qrCode'">|</span>
            <a v-show="mode !== 'phone'" @click="changeMode('phone')">{{
              $t('login.loginWithPhone')
            }}</a>
            <span v-show="mode !== 'qrCode'">|</span>
            <a v-show="mode !== 'qrCode'" @click="changeMode('qrCode')">
              二维码登录
            </a>
          </div>
        </template>
        <template #notice>
          <div v-if="mode === 'sms'" class="notice">
            {{ $t('login.smsNotice') }}
          </div>
          <div
            v-else
            v-show="mode !== 'qrCode'"
            class="notice"
            v-html="
              isElectron ? $t('login.noticeElectron') : $t('login.notice')
            "
          ></div>
        </template>
      </InterfaceLayout>
    </div>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import QRCode from 'qrcode';
import md5 from '@/utils/md5';
import NProgress from 'nprogress';
import { mapMutations } from 'vuex';
import { setCookies } from '@/utils/auth';
import { mobileState } from '@/utils/mobile';
import {
  sendLoginCode,
  loginWithPhone,
  loginWithEmail,
  loginQrCodeKey,
  loginQrCodeCheck,
} from '@/api/auth';

export default {
  name: 'LoginAccount',
  components: { InterfaceLayout },
  data() {
    return {
      processing: false,
      mode: mobileState.isMobile ? 'sms' : 'qrCode',
      countryCode: '+86',
      phoneNumber: '',
      email: '',
      password: '',
      smsCode: '',
      inputFocus: '',
      sending: false,
      cooldown: 0,
      countdown: null,
      error: '',
      requests: new AbortController(),
      qrCodeSvg: '',
      qrTimer: null,
      qrCodeInformation: '',
    };
  },
  computed: {
    isElectron() {
      return process.env.IS_ELECTRON;
    },
    isMobile() {
      return mobileState.isMobile;
    },
    alternatives() {
      return ['sms', 'phone', 'email', 'qrCode'].filter(m => m !== this.mode);
    },
    phone() {
      const countrycode = this.countryCode.trim().replace(/^\+/, '');
      const phone = this.phoneNumber.replace(/[\s-]/g, '');
      if (!/^[1-9]\d{0,2}$/.test(countrycode) || !/^\d{5,14}$/.test(phone))
        return null;
      return { countrycode, phone };
    },
  },
  created() {
    const mode = this.$route.query.mode;
    if (['phone', 'email', 'qrCode'].includes(mode)) this.mode = mode;
    NProgress.done();
    if (this.mode === 'qrCode') this.loadQrCode();
  },
  beforeUnmount() {
    this.requests.abort();
    clearTimeout(this.qrTimer);
    clearInterval(this.countdown);
  },
  methods: {
    ...mapMutations(['updateData']),
    changeMode(mode) {
      if (this.processing || this.sending) return;
      this.requests.abort();
      this.requests = new AbortController();
      clearTimeout(this.qrTimer);
      this.password = this.smsCode = this.error = '';
      this.mode = mode;
      if (mode === 'qrCode') this.loadQrCode();
    },
    showError(response) {
      const data = response?.response?.data ?? response;
      this.error = data?.msg || data?.message || this.$t('login.failed');
    },
    async sendCode() {
      if (this.sending || this.processing || this.cooldown) return;
      if (!this.phone) {
        this.error = this.$t('login.invalidPhone');
        return;
      }
      this.sending = true;
      this.error = '';
      const { signal } = this.requests;
      try {
        const data = await sendLoginCode(this.phone, signal);
        if (signal.aborted) return;
        if (data.code !== 200 || data.data === false)
          return this.showError(data);
        const until = Date.now() + 60000;
        this.cooldown = 60;
        this.countdown = setInterval(() => {
          this.cooldown = Math.max(0, Math.ceil((until - Date.now()) / 1000));
          if (!this.cooldown) clearInterval(this.countdown);
        }, 1000);
      } catch (error) {
        if (!signal.aborted) this.showError(error);
      } finally {
        this.sending = false;
      }
    },
    async login() {
      if (this.processing || this.sending || this.mode === 'qrCode') return;
      const sms = this.mode === 'sms';
      const email = this.mode === 'email';
      if (!email && !this.phone) {
        this.error = this.$t('login.invalidPhone');
        return;
      }
      if (
        (email && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(this.email.trim())) ||
        (sms ? !/^\d+$/.test(this.smsCode) : !this.password)
      ) {
        this.error = this.$t('login.incomplete');
        return;
      }
      const { signal } = this.requests;
      this.processing = true;
      this.error = '';
      try {
        const credentials = sms
          ? { captcha: this.smsCode }
          : { md5_password: md5(this.password) };
        const data = email
          ? await loginWithEmail(
              { email: this.email.trim(), ...credentials },
              signal
            )
          : await loginWithPhone({ ...this.phone, ...credentials }, signal);
        if (signal.aborted) return;
        if (data.code !== 200) return this.showError(data);
        await this.completeLogin(data.cookie, signal);
      } catch (error) {
        if (!signal.aborted) this.showError(error);
      } finally {
        this.processing = false;
      }
    },
    async completeLogin(cookie, signal) {
      if (!cookie) return this.showError();
      setCookies(cookie.replace(/;\s*HttpOnly\b/gi, ''));
      this.password = this.smsCode = '';
      this.updateData({ key: 'user', value: {} });
      this.updateData({ key: 'loginMode', value: 'account' });
      await this.$store.dispatch('fetchUserProfile');
      if (signal.aborted) return;
      await this.$store.dispatch('fetchLikedPlaylist');
      if (!signal.aborted) await this.$router.push({ path: '/library' });
    },
    async loadQrCode() {
      const { signal } = this.requests;
      this.qrCodeSvg = this.qrCodeInformation = '';
      try {
        const result = await loginQrCodeKey(signal);
        if (signal.aborted) return;
        const key = result.data?.unikey;
        if (!key) return this.showError(result);
        const svg = await QRCode.toString(
          'https://music.163.com/login?codekey=' + key,
          {
            width: 192,
            margin: 0,
            color: { dark: '#335eea', light: '#00000000' },
            type: 'svg',
          }
        );
        if (signal.aborted) return;
        this.qrCodeSvg = 'data:image/svg+xml;utf8,' + encodeURIComponent(svg);
        this.qrCodeInformation = '打开网易云音乐APP扫码登录';
        this.qrTimer = setTimeout(() => this.checkQrCode(key, signal), 1000);
      } catch (error) {
        if (!signal.aborted) this.showError(error);
      }
    },
    async checkQrCode(key, signal) {
      try {
        const result = await loginQrCodeCheck(key, signal);
        if (signal.aborted) return;
        if (result.code === 800) return this.loadQrCode();
        if (result.code === 803) {
          this.processing = true;
          this.qrCodeInformation = '登录成功，请稍等...';
          await this.completeLogin(result.cookie, signal);
          return;
        }
        this.qrCodeInformation =
          result.code === 802
            ? '扫描成功，请在手机上确认登录'
            : '打开网易云音乐APP扫码登录';
      } catch (error) {
        if (signal.aborted) return;
        if (this.processing) return this.showError(error);
      } finally {
        if (!signal.aborted) this.processing = false;
      }
      this.qrTimer = setTimeout(() => this.checkQrCode(key, signal), 1000);
    },
  },
};
</script>

<style lang="scss" scoped>
.login {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  margin-top: 32px;
}

.login-container {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
}

.title {
  font-size: 24px;
  font-weight: 700;
  margin-bottom: 48px;
  color: var(--color-text);
}

.section-1 {
  margin-bottom: 16px;
  display: flex;
  align-items: center;
  img {
    height: 64px;
    margin: 20px;
    user-select: none;
  }
}

.section-2 {
  display: flex;
  align-items: center;
  flex-direction: column;
}

.input-box {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 16px;
  color: var(--color-text);

  .container {
    display: flex;
    align-items: center;
    height: 46px;
    background: var(--color-secondary-bg);
    border-radius: 8px;
    width: 300px;
  }

  .svg-icon {
    height: 18px;
    width: 18px;
    color: #aaaaaa;
    margin: {
      left: 12px;
      right: 6px;
    }
  }

  .inputs {
    display: flex;
    width: 85%;
  }

  input {
    font-size: 20px;
    border: none;
    background: transparent;
    width: 100%;
    font-weight: 600;
    margin-top: -1px;
    color: var(--color-text);
  }

  input::placeholder {
    color: var(--color-text);
    opacity: 0.38;
  }

  input#countryCode {
    flex: 3;
  }
  input#phoneNumber {
    flex: 12;
  }

  .active {
    background: var(--color-primary-bg);
    input,
    .svg-icon {
      color: var(--color-primary);
    }
  }
}

.confirm button {
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 20px;
  font-weight: 600;
  background-color: var(--color-primary-bg);
  color: var(--color-primary);
  border-radius: 8px;
  margin-top: 24px;
  transition: 0.2s;
  padding: 8px;
  width: 100%;
  width: 300px;
  &:hover {
    transform: scale(1.06);
  }
  &:active {
    transform: scale(0.94);
  }
}

.other-login {
  margin-top: 24px;
  font-size: 13px;
  color: var(--color-text);
  opacity: 0.68;
  a {
    padding: 0 8px;
  }
}

.login-error {
  color: #d34242;
  font-size: 14px;
  max-width: 300px;
  margin-top: 12px;
}

.notice {
  width: 300px;
  border-top: 1px solid rgba(128, 128, 128);
  margin-top: 48px;
  padding-top: 12px;
  font-size: 12px;
  color: var(--color-text);
  opacity: 0.48;
}

@keyframes loading {
  0% {
    opacity: 0.2;
  }
  20% {
    opacity: 1;
  }
  100% {
    opacity: 0.2;
  }
}

button.loading {
  height: 44px;
  cursor: unset;
  &:hover {
    transform: none;
  }
}
.loading span {
  width: 6px;
  height: 6px;
  background-color: var(--color-primary);
  border-radius: 50%;
  margin: 0 2px;
  animation: loading 1.4s infinite both;
}

.loading span:nth-child(2) {
  animation-delay: 0.2s;
}

.loading span:nth-child(3) {
  animation-delay: 0.4s;
}

.qr-code-container {
  background-color: var(--color-primary-bg);
  padding: 24px 24px 21px 24px;
  border-radius: 1.25rem;
  margin-bottom: 12px;
}
.qr-code-info {
  color: var(--color-text);
  text-align: center;
  margin-bottom: 28px;
}
</style>
