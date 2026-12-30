const { rawRequest } = require('../lib/httpClient');

const LANG_NAMES = {
  auto: '自动识别原语言',
  zh: '简体中文',
  'zh-tw': '繁体中文',
  en: '英语 (English)',
  ja: '日语 (日本語)',
  ko: '韩语 (한국어)',
  fr: '法语 (Français)',
  de: '德语 (Deutsch)',
  es: '西班牙语 (Español)',
  ru: '俄语 (Русский)'
};

const TONE_PROMPTS = {
  standard: '译文自然地道、忠实原意、符合目标语言的母语表达习惯。',
  academic: '译文采用严谨、书面化的学术论文与专业文档风格，术语精准。',
  casual: '译文采用轻松、地道、贴近日常对话的口语化风格。'
};

const PRESETS = {
  deepseek: {
    label: 'DeepSeek 官方',
    baseUrl: 'https://api.deepseek.com/v1',
    model: 'deepseek-chat',
    visionModel: 'gpt-4o-mini',
    guide: {
      summary: '性价比极高，中英翻译与长难句语境解析表现优异',
      links: [{ label: '获取 DeepSeek API Key', url: 'https://platform.deepseek.com/api_keys' }],
      steps: [
        '点击上方按钮登录 DeepSeek 开放平台',
        '进入「API keys」页面点击「创建 API key」并复制',
        '粘贴到下方 API Key 输入框，Base URL 与模型已自动填好',
        '点击「测试」通过后「保存启用」'
      ],
      tip: '新创建的 API Key 仅显示一次，请妥善保存。'
    }
  },
  openai: {
    label: 'OpenAI (GPT)',
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    visionModel: 'gpt-4o-mini',
    guide: {
      summary: 'GPT-4o mini 翻译自然且支持视觉 OCR 识别',
      links: [{ label: '获取 OpenAI API Key', url: 'https://platform.openai.com/api-keys' }],
      steps: [
        '点击上方按钮登录 OpenAI 平台（国内需配置代理）',
        '在「API keys」中点击「Create new secret key」并复制',
        '粘贴到下方 API Key 输入框，如需代理请在顶部填写代理地址',
        '点击「测试」通过后「保存启用」'
      ],
      tip: 'OpenAI API 按量计费，需在 Billing 中确保有可用余额。'
    }
  },
  qwen: {
    label: '通义千问 (阿里云 DashScope)',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    model: 'qwen-plus',
    visionModel: 'qwen-vl-max',
    guide: {
      summary: '国内直连极快，新用户通常有百万 Token 免费体验额度',
      links: [{ label: '前往阿里云百炼拿 Key', url: 'https://bailian.console.aliyun.com/' }],
      steps: [
        '点击上方按钮登录阿里云百炼（DashScope）控制台',
        '在右上角头像或左侧「API-KEY」管理页创建并复制 Key',
        '粘贴到下方 API Key 输入框，Base URL 与模型已自动填好',
        '点击「测试」通过后「保存启用」'
      ],
      tip: '视觉 OCR 默认使用 qwen-vl-max，可直接用于 AI 截图识别。'
    }
  },
  zhipu: {
    label: '智谱清言 (BigModel)',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    model: 'glm-4-flash',
    visionModel: 'glm-4v-flash',
    guide: {
      summary: '国内直连免代理，glm-4-flash / glm-4v-flash 提供免费调用额度',
      links: [{ label: '前往智谱开放平台拿 Key', url: 'https://open.bigmodel.cn/usercenter/apikeys' }],
      steps: [
        '点击上方按钮注册并登录智谱 AI 开放平台',
        '在「API Keys」页面点击「添加新的 API Key」并复制',
        '粘贴到下方 API Key 输入框（默认已选免费模型 glm-4-flash）',
        '点击「测试」通过后「保存启用」'
      ],
      tip: 'glm-4-flash 与视觉模型 glm-4v-flash 均有免费额度，非常适合日常划词与截图 OCR。'
    }
  },
  moonshot: {
    label: 'Kimi (Moonshot)',
    baseUrl: 'https://api.moonshot.cn/v1',
    model: 'moonshot-v1-8k',
    visionModel: 'moonshot-v1-8k-vision-preview',
    guide: {
      summary: '月之暗面官方 API，长上下文与中文润色表达自然',
      links: [{ label: '前往 Kimi 开放平台拿 Key', url: 'https://platform.moonshot.cn/console/api-keys' }],
      steps: [
        '点击上方按钮登录 Moonshot AI 开放平台',
        '在「API Key 管理」中新建并复制你的 Key',
        '粘贴到下方 API Key 输入框，Base URL 与模型已自动填好',
        '点击「测试」通过后「保存启用」'
      ],
      tip: '新用户可先在控制台查看账户体验额度是否已发放。'
    }
  },
  siliconflow: {
    label: '硅基流动 (SiliconFlow)',
    baseUrl: 'https://api.siliconflow.cn/v1',
    model: 'deepseek-ai/DeepSeek-V3',
    visionModel: 'Qwen/Qwen2.5-VL-72B-Instruct',
    guide: {
      summary: '国内聚合推理平台，直连速度稳定，一个 Key 可调用多款开源大模型',
      links: [{ label: '前往硅基流动拿 Key', url: 'https://cloud.siliconflow.cn/account/ak' }],
      steps: [
        '点击上方按钮注册并登录硅基流动控制台',
        '在「API 密钥」页面新建并复制密钥（sk- 开头）',
        '粘贴到下方 API Key 输入框，默认使用 DeepSeek-V3',
        '点击「测试」通过后「保存启用」'
      ],
      tip: '如需免费模型，可将模型名改为平台标注免费的型号。'
    }
  },
  gemini: {
    label: 'Google Gemini (OpenAI 兼容)',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    model: 'gemini-2.5-flash',
    visionModel: 'gemini-2.5-flash',
    guide: {
      summary: 'Google AI Studio 提供免费层级额度，翻译速度极快且支持视觉 OCR',
      links: [{ label: '前往 Google AI Studio 拿 Key', url: 'https://aistudio.google.com/apikey' }],
      steps: [
        '点击上方按钮登录 Google AI Studio（国内需配置代理）',
        '点击「Create API key」创建并复制密钥',
        '粘贴到下方 API Key 输入框，并在顶部填写可用代理地址',
        '点击「测试」通过后「保存启用」'
      ],
      tip: 'Gemini 2.5 Flash 同时支持文本翻译与截图视觉识别。'
    }
  },
  ollama: {
    label: 'Ollama 本地模型（免 Key）',
    baseUrl: 'http://127.0.0.1:11434/v1',
    model: 'qwen2.5:7b',
    visionModel: 'llava',
    guide: {
      summary: '完全离线本地运行，无需 API Key，保护隐私零费用',
      links: [{ label: '下载 Ollama', url: 'https://ollama.com/download' }],
      steps: [
        '点击上方按钮下载并安装 Ollama 客户端',
        '在终端执行 ollama run qwen2.5:7b 拉取并启动本地模型',
        'API Key 留空即可，确认 Base URL 为 http://127.0.0.1:11434/v1',
        '点击「测试」通过后「保存启用」'
      ],
      tip: '若电脑拉取了其他模型，请把「翻译模型名称」改为 ollama list 显示的名称。'
    }
  }
};

module.exports = {
  id: 'ai_llm',
  name: 'AI 语境翻译 (大模型)',
  badge: 'AppKey · 流式',
  iconText: 'AI',
  iconClass: 'ai',
  description: '填写 API Key 即可接入 DeepSeek / OpenAI / 通义千问 / 智谱 / Kimi / Gemini / 本地 Ollama，支持流式输出与 AI 视觉 OCR',
  requiresKey: true,
  presets: PRESETS,
  guide: PRESETS.deepseek.guide,
  fields: [
    {
      key: 'preset',
      label: '快速选择厂商预设',
      type: 'preset',
      options: Object.entries(PRESETS).map(([value, p]) => ({ value, label: p.label }))
    },
    {
      key: 'apiKey',
      label: 'API Key (AppKey)',
      type: 'password',
      placeholder: 'sk-xxxxxxxxxxxxxxxxxxxx（Ollama 本地可留空）'
    },
    {
      key: 'baseUrl',
      label: 'API Base URL',
      type: 'text',
      placeholder: 'https://api.deepseek.com/v1'
    },
    {
      key: 'model',
      label: '翻译模型名称',
      type: 'text',
      placeholder: 'deepseek-chat / gpt-4o-mini / qwen-plus'
    },
    {
      key: 'visionModel',
      label: '视觉 OCR 模型（用于 AI 截图识别）',
      type: 'text',
      placeholder: 'gpt-4o-mini / qwen-vl-max / glm-4v-flash'
    }
  ],

  async translate({ text, from = 'auto', to = 'zh', tone = 'standard', pluginConfig = {}, proxyUrl = '', onChunk = null }) {
    const t0 = Date.now();
    const baseUrl = (pluginConfig.baseUrl || 'https://api.deepseek.com/v1').trim().replace(/\/+$/, '');
    const apiKey = (pluginConfig.apiKey || '').trim();
    const model = (pluginConfig.model || 'deepseek-chat').trim();
    const isLocal = /^https?:\/\/(127\.0\.0\.1|localhost)/i.test(baseUrl);

    if (!apiKey && !isLocal) {
      throw new Error('请先在右上角「插件设置」中填写 AI 模型的 API Key');
    }

    const targetName = LANG_NAMES[to] || '简体中文';
    const sourceName = LANG_NAMES[from] || '自动识别原语言';
    const toneGuide = TONE_PROMPTS[tone] || TONE_PROMPTS.standard;

    const systemPrompt = [
      '你是一位顶级专业翻译与语言顾问。',
      `任务：将用户输入从「${sourceName}」翻译为「${targetName}」。`,
      `风格要求：${toneGuide}`,
      '输出格式严格遵守：直接输出译文本身；如果原文包含关键术语、典故、习语或容易误解的语法点，另起一行输出 `---NOTE---` 后用 1~2 句简明中文给出语境小贴士；若无需解释则不要输出 `---NOTE---`。不要输出任何多余客套话。'
    ].join('\n');

    const endpoint = baseUrl.endsWith('/chat/completions') ? baseUrl : `${baseUrl}/chat/completions`;
    const headers = {
      'Content-Type': 'application/json'
    };
    if (apiKey) {
      headers.Authorization = `Bearer ${apiKey}`;
    }

    const useStream = typeof onChunk === 'function';
    let fullContent = '';
    let sseBuffer = '';

    const res = await rawRequest(endpoint, {
      method: 'POST',
      headers,
      body: {
        model,
        temperature: 0.25,
        stream: useStream,
        messages: [
          { role: 'system', content: systemPrompt },
          { role: 'user', content: text }
        ]
      },
      timeoutMs: 45000,
      proxyUrl,
      onData: useStream
        ? (chunk, statusCode) => {
            if (statusCode !== 200) return;
            sseBuffer += chunk;
            const lines = sseBuffer.split(/\r?\n/);
            sseBuffer = lines.pop() || '';
            for (const line of lines) {
              const trimmed = line.trim();
              if (!trimmed || !trimmed.startsWith('data:')) continue;
              const payload = trimmed.slice(5).trim();
              if (payload === '[DONE]') continue;
              try {
                const parsed = JSON.parse(payload);
                const delta = parsed.choices && parsed.choices[0] && parsed.choices[0].delta && parsed.choices[0].delta.content;
                if (delta) {
                  fullContent += delta;
                  onChunk(delta, fullContent);
                }
              } catch {
                // wait for complete json chunk
              }
            }
          }
        : null
    });

    if (res.status !== 200) {
      let detail = '';
      try {
        const errJson = res.json();
        detail = errJson.error?.message || errJson.message || '';
      } catch {
        detail = res.text.slice(0, 140);
      }
      throw new Error(`AI 接口错误 (HTTP ${res.status})${detail ? `: ${detail}` : ''}`);
    }

    if (!useStream) {
      const data = res.json();
      fullContent = data.choices?.[0]?.message?.content || '';
    }

    const [mainText, notePart] = fullContent.split('---NOTE---');
    return {
      text: (mainText || '').trim(),
      note: (notePart || '').trim(),
      model,
      latencyMs: Date.now() - t0
    };
  }
};
