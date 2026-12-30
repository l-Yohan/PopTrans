const { rawRequest } = require('../lib/httpClient');

const LANG_MAP = {
  auto: 'auto',
  zh: 'zh',
  'zh-tw': 'cht',
  en: 'en',
  ja: 'ja',
  ko: 'ko',
  fr: 'fr',
  de: 'de',
  es: 'es',
  ru: 'ru'
};

module.exports = {
  id: 'niutrans',
  name: '小牛翻译 (NiuTrans)',
  badge: 'API Key · 20万/天免费',
  iconText: '牛',
  iconClass: 'niutrans',
  description: '国内高口碑翻译引擎，支持 450+ 语种，每天 20 万字符免费额度',
  requiresKey: true,
  guide: {
    summary: '支持 450+ 语种，每天 20 万字符免费额度，注册简单',
    links: [
      { label: '前往小牛开放平台拿 Key', url: 'https://niutrans.com/' }
    ],
    steps: [
      '点击上方按钮注册并登录小牛翻译开放平台',
      '进入右上角「控制台」→「个人中心 / API 应用」',
      '在「文本翻译 API」栏查看并复制你的 API KEY',
      '粘贴到下方输入框，点「测试」通过后「保存启用」'
    ],
    tip: '免费版每天有 20 万字符额度，个人日常划词完全够用。'
  },
  fields: [
    {
      key: 'apiKey',
      label: '小牛 API Key',
      type: 'password',
      placeholder: '在 niutrans.com 控制台获取'
    }
  ],

  async translate({ text, from = 'auto', to = 'zh', pluginConfig = {}, proxyUrl = '' }) {
    const t0 = Date.now();
    const apiKey = (pluginConfig.apiKey || '').trim();
    if (!apiKey) {
      throw new Error('请先在「插件 / Key」中填写小牛翻译 API Key');
    }

    const res = await rawRequest('https://api.niutrans.com/NiuTransServer/translation', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: {
        from: LANG_MAP[from] || 'auto',
        to: LANG_MAP[to] || 'zh',
        apikey: apiKey,
        src_text: text
      },
      timeoutMs: 12000,
      proxyUrl
    });

    const data = res.json();
    if (data.error_code) {
      throw new Error(`小牛翻译错误 (${data.error_code}): ${data.error_msg || '请检查 API Key'}`);
    }

    return {
      text: (data.tgt_text || '').trim(),
      detectedLang: data.from || '',
      latencyMs: Date.now() - t0
    };
  }
};
