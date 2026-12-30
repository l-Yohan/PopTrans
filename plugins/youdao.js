const crypto = require('crypto');
const { rawRequest } = require('../lib/httpClient');

const LANG_MAP = {
  auto: 'auto',
  zh: 'zh-CHS',
  'zh-tw': 'zh-CHT',
  en: 'en',
  ja: 'ja',
  ko: 'ko',
  fr: 'fr',
  de: 'de',
  es: 'es',
  ru: 'ru'
};

function truncateInput(q) {
  const len = q.length;
  if (len <= 20) return q;
  return q.substring(0, 10) + len + q.substring(len - 10, len);
}

module.exports = {
  id: 'youdao',
  name: '有道智云翻译',
  badge: 'appKey + 密钥',
  iconText: '有',
  iconClass: 'youdao',
  description: '填写有道智云开放平台应用 ID (appKey) 与应用密钥，专业中英长句与词典翻译',
  requiresKey: true,
  guide: {
    summary: '网易有道官方 API，专业中英长句与词典翻译，新用户有体验金',
    links: [
      { label: '前往有道智云控制台', url: 'https://ai.youdao.com/console.s' }
    ],
    steps: [
      '点击上方按钮注册/登录有道智云 AI 开放平台',
      '在「业务指南 / 自然语言翻译」下开通「文本翻译」服务',
      '在「应用管理 → 我的应用」创建应用（接入方式选 API）并绑定文本翻译服务',
      '复制应用详情里的「应用 ID (appKey)」与「应用密钥」，填入下方测试并保存'
    ],
    tip: '记得把新创建的应用和「文本翻译」实例绑定，否则会报 108/110 错误码。'
  },
  fields: [
    {
      key: 'appKey',
      label: '应用 ID (appKey)',
      type: 'text',
      placeholder: '在 ai.youdao.com 获取'
    },
    {
      key: 'appSecret',
      label: '应用密钥 (appSecret)',
      type: 'password',
      placeholder: '填写你的有道智云应用密钥'
    }
  ],

  async translate({ text, from = 'auto', to = 'zh', pluginConfig = {}, proxyUrl = '' }) {
    const t0 = Date.now();
    const appKey = (pluginConfig.appKey || '').trim();
    const appSecret = (pluginConfig.appSecret || '').trim();
    if (!appKey || !appSecret) {
      throw new Error('请先在「插件设置」中填写有道智云的 appKey 和应用密钥');
    }

    const salt = crypto.randomUUID ? crypto.randomUUID() : String(Date.now());
    const curtime = String(Math.round(Date.now() / 1000));
    const signStr = appKey + truncateInput(text) + salt + curtime + appSecret;
    const sign = crypto.createHash('sha256').update(signStr).digest('hex');

    const form = new URLSearchParams({
      q: text,
      from: LANG_MAP[from] || 'auto',
      to: LANG_MAP[to] || 'zh-CHS',
      appKey,
      salt,
      sign,
      signType: 'v3',
      curtime
    });

    const res = await rawRequest('https://openapi.youdao.com/api', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/x-www-form-urlencoded'
      },
      body: form.toString(),
      timeoutMs: 12000,
      proxyUrl
    });

    const data = res.json();
    if (data.errorCode !== '0') {
      throw new Error(`有道翻译错误 (Code ${data.errorCode})，请检查 appKey / 密钥或账户余额`);
    }
    const translated = Array.isArray(data.translation) ? data.translation.join('\n') : '';
    return {
      text: translated,
      latencyMs: Date.now() - t0
    };
  }
};
