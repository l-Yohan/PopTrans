use chrono::Utc;
use futures_util::StreamExt;
use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type HmacSha256 = Hmac<Sha256>;
type HmacSha1 = Hmac<Sha1>;

pub fn build_http_client(proxy_url: &str, timeout: Duration) -> Result<Client, String> {
    // Cloned clients share connections. Bound the cache when proxy settings change.
    type Clients = HashMap<(String, Duration), Client>;
    static POOL: OnceLock<Mutex<Clients>> = OnceLock::new();
    let pool = POOL.get_or_init(Default::default);
    let key = (proxy_url.trim().to_owned(), timeout);
    if let Some(client) = pool.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(client.clone());
    }
    let mut builder = Client::builder()
        .timeout(timeout)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36");

    let trimmed = proxy_url.trim();
    if !trimmed.is_empty() {
        let normalized = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("http://{}", trimmed)
        };
        let proxy = reqwest::Proxy::all(&normalized)
            .map_err(|e| format!("代理地址无效 ({}): {}", normalized, e))?;
        builder = builder.no_proxy().proxy(proxy);
    }

    let client = builder.build().map_err(|e| format!("创建 HTTP 客户端失败: {}", e))?;
    let mut clients = pool.lock().unwrap_or_else(|e| e.into_inner());
    if clients.len() >= 12 {
        clients.clear();
    }
    clients.insert(key, client.clone());
    Ok(client)
}

pub fn is_single_english_word(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[a-zA-Z][a-zA-Z'\-]{0,30}$").unwrap());
    re.is_match(text.trim())
}

pub fn hmac_sha256_bytes(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC can take key of any size");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

pub fn sha256_hex(msg: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(msg.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn hmac_sha1_base64(key: &[u8], msg: &[u8]) -> String {
    use base64::Engine;
    let mut mac = HmacSha1::new_from_slice(key).expect("HMAC-SHA1 key");
    mac.update(msg);
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

pub fn md5_hex(msg: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(msg.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn aliyun_percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", b));
        }
    }
    out
}

pub fn youdao_truncate_input(q: &str) -> String {
    let chars: Vec<char> = q.chars().collect();
    let len = chars.len();
    if len <= 20 {
        q.to_string()
    } else {
        let head: String = chars[..10].iter().collect();
        let tail: String = chars[len - 10..].iter().collect();
        format!("{}{}{}", head, len, tail)
    }
}

pub fn ai_presets() -> Value {
    json!({
        "deepseek": {
            "label": "DeepSeek 官方",
            "baseUrl": "https://api.deepseek.com/v1",
            "model": "deepseek-chat",
            "visionModel": "gpt-4o-mini",
            "guide": {
                "summary": "性价比极高，中英翻译与长难句语境解析表现优异",
                "links": [{ "label": "获取 DeepSeek API Key", "url": "https://platform.deepseek.com/api_keys" }],
                "steps": [
                    "点击上方按钮登录 DeepSeek 开放平台",
                    "进入「API keys」页面点击「创建 API key」并复制",
                    "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "新创建的 API Key 仅显示一次，请妥善保存。"
            }
        },
        "openai": {
            "label": "OpenAI (GPT)",
            "baseUrl": "https://api.openai.com/v1",
            "model": "gpt-4o-mini",
            "visionModel": "gpt-4o-mini",
            "guide": {
                "summary": "GPT-4o mini 翻译自然且支持视觉 OCR 识别",
                "links": [{ "label": "获取 OpenAI API Key", "url": "https://platform.openai.com/api-keys" }],
                "steps": [
                    "点击上方按钮登录 OpenAI 平台（国内需配置代理）",
                    "在「API keys」中点击「Create new secret key」并复制",
                    "粘贴到下方 API Key 输入框，如需代理请在顶部填写代理地址",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "OpenAI API 按量计费，需在 Billing 中确保有可用余额。"
            }
        },
        "qwen": {
            "label": "通义千问 (阿里云 DashScope)",
            "baseUrl": "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "model": "qwen-plus",
            "visionModel": "qwen-vl-max",
            "guide": {
                "summary": "国内直连极快，新用户通常有百万 Token 免费体验额度",
                "links": [{ "label": "前往阿里云百炼拿 Key", "url": "https://bailian.console.aliyun.com/" }],
                "steps": [
                    "点击上方按钮登录阿里云百炼（DashScope）控制台",
                    "在右上角头像或左侧「API-KEY」管理页创建并复制 Key",
                    "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "视觉 OCR 默认使用 qwen-vl-max，可直接用于 AI 截图识别。"
            }
        },
        "zhipu": {
            "label": "智谱清言 (BigModel)",
            "baseUrl": "https://open.bigmodel.cn/api/paas/v4",
            "model": "glm-4-flash",
            "visionModel": "glm-4v-flash",
            "guide": {
                "summary": "国内直连免代理，glm-4-flash / glm-4v-flash 提供免费调用额度",
                "links": [{ "label": "前往智谱开放平台拿 Key", "url": "https://open.bigmodel.cn/usercenter/apikeys" }],
                "steps": [
                    "点击上方按钮注册并登录智谱 AI 开放平台",
                    "在「API Keys」页面点击「添加新的 API Key」并复制",
                    "粘贴到下方 API Key 输入框（默认已选免费模型 glm-4-flash）",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "glm-4-flash 与视觉模型 glm-4v-flash 均有免费额度，非常适合日常划词与截图 OCR。"
            }
        },
        "moonshot": {
            "label": "Kimi (Moonshot)",
            "baseUrl": "https://api.moonshot.cn/v1",
            "model": "moonshot-v1-8k",
            "visionModel": "moonshot-v1-8k-vision-preview",
            "guide": {
                "summary": "月之暗面官方 API，长上下文与中文润色表达自然",
                "links": [{ "label": "前往 Kimi 开放平台拿 Key", "url": "https://platform.moonshot.cn/console/api-keys" }],
                "steps": [
                    "点击上方按钮登录 Moonshot AI 开放平台",
                    "在「API Key 管理」中新建并复制你的 Key",
                    "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "新用户可先在控制台查看账户体验额度是否已发放。"
            }
        },
        "siliconflow": {
            "label": "硅基流动 (SiliconFlow)",
            "baseUrl": "https://api.siliconflow.cn/v1",
            "model": "deepseek-ai/DeepSeek-V3",
            "visionModel": "Qwen/Qwen2.5-VL-72B-Instruct",
            "guide": {
                "summary": "国内聚合推理平台，直连速度稳定，一个 Key 可调用多款开源大模型",
                "links": [{ "label": "前往硅基流动拿 Key", "url": "https://cloud.siliconflow.cn/account/ak" }],
                "steps": [
                    "点击上方按钮注册并登录硅基流动控制台",
                    "在「API 密钥」页面新建并复制密钥（sk- 开头）",
                    "粘贴到下方 API Key 输入框，默认使用 DeepSeek-V3",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "如需免费模型，可将模型名改为平台标注免费的型号。"
            }
        },
        "gemini": {
            "label": "Google Gemini (OpenAI 兼容)",
            "baseUrl": "https://generativelanguage.googleapis.com/v1beta/openai",
            "model": "gemini-2.5-flash",
            "visionModel": "gemini-2.5-flash",
            "guide": {
                "summary": "Google AI Studio 提供免费层级额度，翻译速度极快且支持视觉 OCR",
                "links": [{ "label": "前往 Google AI Studio 拿 Key", "url": "https://aistudio.google.com/apikey" }],
                "steps": [
                    "点击上方按钮登录 Google AI Studio（国内需配置代理）",
                    "点击「Create API key」创建并复制密钥",
                    "粘贴到下方 API Key 输入框，并在顶部填写可用代理地址",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "Gemini 2.5 Flash 同时支持文本翻译与截图视觉识别。"
            }
        },
        "ollama": {
            "label": "Ollama 本地模型（免 Key）",
            "baseUrl": "http://127.0.0.1:11434/v1",
            "model": "qwen2.5:7b",
            "visionModel": "llava",
            "guide": {
                "summary": "完全离线本地运行，无需 API Key，保护隐私零费用",
                "links": [{ "label": "下载 Ollama", "url": "https://ollama.com/download" }],
                "steps": [
                    "点击上方按钮下载并安装 Ollama 客户端",
                    "在终端执行 ollama run qwen2.5:7b 拉取并启动本地模型",
                    "API Key 留空即可，确认 Base URL 为 http://127.0.0.1:11434/v1",
                    "点击「测试」通过后「保存启用」"
                ],
                "tip": "若电脑拉取了其他模型，请把「翻译模型名称」改为 ollama list 显示的名称。"
            }
        }
    })
}

pub fn get_all_plugins_raw() -> Vec<Value> {
    let presets = ai_presets();
    let deepseek_guide = presets["deepseek"]["guide"].clone();
    vec![
        json!({
            "id": "dict_free",
            "name": "有道 / 牛津词典",
            "badge": "单字自动展开",
            "iconText": "词",
            "iconClass": "dict",
            "description": "查询单个英文单词时自动激活，展示英/美音标、词性释义、双语例句与近义词",
            "requiresKey": false,
            "wordOnly": true,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": Value::Null,
            "fields": []
        }),
        json!({
            "id": "ai_llm",
            "name": "AI 语境翻译 (大模型)",
            "badge": "AppKey · 流式",
            "iconText": "AI",
            "iconClass": "ai",
            "description": "填写 API Key 即可接入 DeepSeek / OpenAI / 通义千问 / 智谱 / Kimi / Gemini / 本地 Ollama，支持流式输出与 AI 视觉 OCR",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": presets,
            "guide": deepseek_guide,
            "fields": [
                {
                    "key": "preset",
                    "label": "快速选择厂商预设",
                    "type": "preset",
                    "options": [
                        { "value": "deepseek", "label": "DeepSeek 官方" },
                        { "value": "openai", "label": "OpenAI (GPT)" },
                        { "value": "qwen", "label": "通义千问 (阿里云 DashScope)" },
                        { "value": "zhipu", "label": "智谱清言 (BigModel)" },
                        { "value": "moonshot", "label": "Kimi (Moonshot)" },
                        { "value": "siliconflow", "label": "硅基流动 (SiliconFlow)" },
                        { "value": "gemini", "label": "Google Gemini (OpenAI 兼容)" },
                        { "value": "ollama", "label": "Ollama 本地模型（免 Key）" }
                    ]
                },
                { "key": "apiKey", "label": "API Key (AppKey)", "type": "password", "placeholder": "sk-xxxxxxxxxxxxxxxxxxxx（Ollama 本地可留空）" },
                { "key": "baseUrl", "label": "API Base URL", "type": "text", "placeholder": "https://api.deepseek.com/v1" },
                { "key": "model", "label": "翻译模型名称", "type": "text", "placeholder": "deepseek-chat / gpt-4o-mini / qwen-plus" },
                { "key": "visionModel", "label": "视觉 OCR 模型（用于 AI 截图识别）", "type": "text", "placeholder": "gpt-4o-mini / qwen-vl-max / glm-4v-flash" }
            ]
        }),
        json!({
            "id": "bing_free",
            "name": "微软 Bing 翻译",
            "badge": "免 Key · 稳定",
            "iconText": "Bi",
            "iconClass": "bing",
            "description": "无需配置 AppKey，国内直连稳定快速，自动检测语种",
            "requiresKey": false,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": Value::Null,
            "fields": []
        }),
        json!({
            "id": "google_free",
            "name": "Google 翻译",
            "badge": "免 Key · 多语种",
            "iconText": "G",
            "iconClass": "google",
            "description": "无需 AppKey，覆盖 130+ 语种（如网络受限可在插件顶部配置代理或自定义域名）",
            "requiresKey": false,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "免 Key 开箱即用，支持 130+ 语种",
                "links": [],
                "steps": [
                    "默认无需填写任何配置，直接打开右上角开关即可使用",
                    "如遇国内直连超时，可在插件页顶部「全局代理」填入本地代理地址（如 http://127.0.0.1:7890）",
                    "或者在此填入可用的 Google 翻译反代域名后点「测试」并「保存启用」"
                ],
                "tip": "接口域名仅填主机名（如 translate.googleapis.com），无需带 https://。"
            },
            "fields": [
                { "key": "mirrorHost", "label": "接口域名（可选）", "type": "text", "placeholder": "translate.googleapis.com" }
            ]
        }),
        json!({
            "id": "niutrans",
            "name": "小牛翻译 (NiuTrans)",
            "badge": "API Key · 20万/天免费",
            "iconText": "牛",
            "iconClass": "niutrans",
            "description": "国内高口碑翻译引擎，支持 450+ 语种，每天 20 万字符免费额度",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "支持 450+ 语种，每天 20 万字符免费额度，注册简单",
                "links": [{ "label": "前往小牛开放平台拿 Key", "url": "https://niutrans.com/" }],
                "steps": [
                    "点击上方按钮注册并登录小牛翻译开放平台",
                    "进入右上角「控制台」→「个人中心 / API 应用」",
                    "在「文本翻译 API」栏查看并复制你的 API KEY",
                    "粘贴到下方输入框，点「测试」通过后「保存启用」"
                ],
                "tip": "免费版每天有 20 万字符额度，个人日常划词完全够用。"
            },
            "fields": [
                { "key": "apiKey", "label": "小牛 API Key", "type": "password", "placeholder": "在 niutrans.com 控制台获取" }
            ]
        }),
        json!({
            "id": "caiyun",
            "name": "彩云小译 (Caiyun)",
            "badge": "Token · 中英日地道",
            "iconText": "彩",
            "iconClass": "caiyun",
            "description": "经典必装翻译引擎，中/英/日互译流畅自然，国内直连极快",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "中/英/日互译流畅自然，国内直连极快",
                "links": [{ "label": "前往彩云控制台拿 Token", "url": "https://dashboard.caiyunapp.com/" }],
                "steps": [
                    "点击上方按钮注册并登录彩云科技开放平台，按提示完成开发者信息填写",
                    "在应用管理中创建应用，类型选择「彩云小译 API」",
                    "在左侧「我的令牌 / 令牌列表」中复制你的 Token",
                    "粘贴到下方「彩云小译 Token」输入框，点「测试」通过后「保存启用」"
                ],
                "tip": "彩云小译目前仅支持中、英、日互译。"
            },
            "fields": [
                { "key": "token", "label": "彩云小译 Token", "type": "password", "placeholder": "在 dashboard.caiyunapp.com 获取" }
            ]
        }),
        json!({
            "id": "tencent",
            "name": "腾讯翻译君 (TMT)",
            "badge": "SecretId/Key · 500万/月",
            "iconText": "腾",
            "iconClass": "tencent",
            "description": "腾讯云机器翻译官方 API，每月 500 万字符免费额度，响应极快",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "每月 500 万字符免费额度，响应极快（需先开通服务再拿密钥）",
                "links": [
                    { "label": "1. 开通机器翻译", "url": "https://console.cloud.tencent.com/tmt" },
                    { "label": "2. 获取 API 密钥", "url": "https://console.cloud.tencent.com/cam/capi" }
                ],
                "steps": [
                    "登录腾讯云并完成个人实名认证",
                    "点上方「1. 开通机器翻译」，勾选协议免费开通文本翻译服务",
                    "点上方「2. 获取 API 密钥」，新建密钥并复制 SecretId 与 SecretKey（推荐用授予 QcloudTMTFullAccess 权限的子账号）",
                    "粘贴到下方对应输入框，地域默认 ap-beijing 即可，点「测试」通过后「保存启用」"
                ],
                "tip": "超出每月 500 万免费额度后按量计费，可在控制台设置额度告警。"
            },
            "fields": [
                { "key": "secretId", "label": "SecretId", "type": "text", "placeholder": "在腾讯云访问管理 API 密钥处获取" },
                { "key": "secretKey", "label": "SecretKey", "type": "password", "placeholder": "填写你的 SecretKey" },
                { "key": "region", "label": "地域 Region（默认 ap-beijing）", "type": "text", "placeholder": "ap-beijing / ap-shanghai / ap-guangzhou" }
            ]
        }),
        json!({
            "id": "volcengine",
            "name": "火山翻译 (字节跳动)",
            "badge": "AK/SK · 200万/月",
            "iconText": "火",
            "iconClass": "volc",
            "description": "字节跳动火山引擎机器翻译，每月 200 万字符免费额度，译文质量口碑极高",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "字节跳动出品，每月 200 万字符免费额度，译文质量口碑极高",
                "links": [
                    { "label": "1. 开通机器翻译", "url": "https://console.volcengine.com/translate" },
                    { "label": "2. 获取 API 密钥", "url": "https://console.volcengine.com/iam/keymanage/" }
                ],
                "steps": [
                    "注册并登录火山引擎，完成个人实名认证",
                    "点上方「1. 开通机器翻译」，进入服务页点击「立即开通」",
                    "点上方「2. 获取 API 密钥」（或新建拥有 TranslateFullAccess 权限的子用户），新建并复制 Access Key ID 与 Secret Access Key",
                    "填入下方输入框，点「测试」通过后「保存启用」"
                ],
                "tip": "Secret Access Key 创建后请及时妥善保存。"
            },
            "fields": [
                { "key": "accessKeyId", "label": "Access Key ID", "type": "text", "placeholder": "在火山引擎密钥管理获取" },
                { "key": "secretAccessKey", "label": "Secret Access Key", "type": "password", "placeholder": "填写你的 Secret Access Key" }
            ]
        }),
        json!({
            "id": "aliyun",
            "name": "阿里云机器翻译",
            "badge": "AK/SK · 100万/月",
            "iconText": "阿",
            "iconClass": "aliyun",
            "description": "阿里云机器翻译通用版，每月 100 万字符免费额度，电商与技术文档表现出色",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "每月 100 万字符免费额度，电商与技术文档表现出色",
                "links": [
                    { "label": "1. 开通机器翻译", "url": "https://mt.console.aliyun.com/basic" },
                    { "label": "2. 获取 AccessKey", "url": "https://ram.console.aliyun.com/manage/ak" }
                ],
                "steps": [
                    "登录阿里云并完成实名认证",
                    "点上方「1. 开通机器翻译」，免费开通「机器翻译通用版」",
                    "点上方「2. 获取 AccessKey」，创建并复制 AccessKey ID 与 AccessKey Secret（推荐用授予 AliyunMTFullAccess 的 RAM 子用户）",
                    "粘贴到下方输入框，点「测试」通过后「保存启用」"
                ],
                "tip": "AccessKey Secret 仅在创建时显示一次，请注意保存。"
            },
            "fields": [
                { "key": "accessKeyId", "label": "AccessKey ID", "type": "text", "placeholder": "在阿里云 RAM 控制台获取" },
                { "key": "accessKeySecret", "label": "AccessKey Secret", "type": "password", "placeholder": "填写你的 AccessKey Secret" }
            ]
        }),
        json!({
            "id": "deepl",
            "name": "DeepL 翻译",
            "badge": "AppKey / DeepLX",
            "iconText": "DL",
            "iconClass": "deepl",
            "description": "填写 DeepL 官方 API Key（支持免费版 :fx 与 Pro 版），或填写自建 DeepLX 接口地址",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "欧美语系译文质量标杆，Free 版每月 50 万字符免费，也支持自建 DeepLX",
                "links": [{ "label": "前往 DeepL 获取 Auth Key", "url": "https://www.deepl.com/your-account/keys" }],
                "steps": [
                    "点击上方按钮登录 DeepL 账号并订阅「DeepL API Free」（需绑定验证卡，免费额度内不扣费）",
                    "在「API Keys & Limits」页面复制以 :fx 结尾的 Auth Key",
                    "粘贴到下方 Auth Key 输入框（自定义 DeepLX 地址留空即走官方）",
                    "如直连超时可在插件页顶部配置代理，点「测试」通过后「保存启用」"
                ],
                "tip": "如果你有自建或第三方 DeepLX 接口，直接填「自定义 DeepLX 地址」即可免官方 Key。"
            },
            "fields": [
                { "key": "apiKey", "label": "DeepL Auth Key", "type": "password", "placeholder": "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx:fx" },
                { "key": "customUrl", "label": "自定义 DeepLX 地址（可选，留空走官方）", "type": "text", "placeholder": "例如 http://127.0.0.1:1188/translate" }
            ]
        }),
        json!({
            "id": "baidu",
            "name": "百度翻译 API",
            "badge": "AppID + 密钥",
            "iconText": "百",
            "iconClass": "baidu",
            "description": "填写百度翻译开放平台 APP ID 与密钥（每月免费 100 万字符，国内极速稳定）",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "实名认证后每月 100 万字符免费额度（标准版），国内极速稳定",
                "links": [{ "label": "前往百度翻译开放平台", "url": "https://api.fanyi.baidu.com/" }],
                "steps": [
                    "点击上方按钮注册/登录百度翻译开放平台并完成开发者认证",
                    "点击「立即使用」开通「通用文本翻译 API」",
                    "进入「管理控制台」→「开发者信息」，复制 APP ID 和密钥",
                    "填入下方两个输入框，点「测试」通过后「保存启用」"
                ],
                "tip": "完成个人认证（免费）后，免费额度可从每月 5 万提升至 100 万字符。"
            },
            "fields": [
                { "key": "appId", "label": "APP ID", "type": "text", "placeholder": "在 fanyi-api.baidu.com 获取" },
                { "key": "appKey", "label": "密钥 (Secret Key)", "type": "password", "placeholder": "填写你的百度翻译密钥" }
            ]
        }),
        json!({
            "id": "youdao",
            "name": "有道智云翻译",
            "badge": "appKey + 密钥",
            "iconText": "有",
            "iconClass": "youdao",
            "description": "填写有道智云开放平台应用 ID (appKey) 与应用密钥，专业中英长句与词典翻译",
            "requiresKey": true,
            "wordOnly": false,
            "isCustom": false,
            "fileName": "",
            "presets": Value::Null,
            "guide": {
                "summary": "网易有道官方 API，专业中英长句与词典翻译，新用户有体验金",
                "links": [{ "label": "前往有道智云控制台", "url": "https://ai.youdao.com/console.s" }],
                "steps": [
                    "点击上方按钮注册/登录有道智云 AI 开放平台",
                    "在「业务指南 / 自然语言翻译」下开通「文本翻译」服务",
                    "在「应用管理 → 我的应用」创建应用（接入方式选 API）并绑定文本翻译服务",
                    "复制应用详情里的「应用 ID (appKey)」与「应用密钥」，填入下方测试并保存"
                ],
                "tip": "记得把新创建的应用和「文本翻译」实例绑定，否则会报 108/110 错误码。"
            },
            "fields": [
                { "key": "appKey", "label": "应用 ID (appKey)", "type": "text", "placeholder": "在 ai.youdao.com 获取" },
                { "key": "appSecret", "label": "应用密钥 (appSecret)", "type": "password", "placeholder": "填写你的有道智云应用密钥" }
            ]
        }),
    ]
}

pub fn get_plugins_metadata(plugin_order: &[String]) -> Vec<Value> {
    let mut plugins = get_all_plugins_raw();
    if !plugin_order.is_empty() {
        let mut rank: HashMap<&str, usize> = HashMap::new();
        for (idx, id) in plugin_order.iter().enumerate() {
            rank.entry(id.as_str()).or_insert(idx);
        }
        plugins.sort_by_key(|p| {
            p.get("id")
                .and_then(|v| v.as_str())
                .and_then(|id| rank.get(id).copied())
                .unwrap_or(9999)
        });
    }
    plugins
}

pub fn plugin_meta_lite(p: &Value) -> Value {
    json!({
        "id": p.get("id").cloned().unwrap_or(Value::Null),
        "name": p.get("name").cloned().unwrap_or(Value::Null),
        "badge": p.get("badge").cloned().unwrap_or(Value::Null),
        "iconText": p.get("iconText").cloned().unwrap_or(Value::Null),
        "iconClass": p.get("iconClass").cloned().unwrap_or(Value::Null)
    })
}

pub fn is_plugin_applicable(plugin_id: &str, text: &str) -> bool {
    if plugin_id == "dict_free" {
        is_single_english_word(text)
    } else {
        true
    }
}

pub fn select_active_plugins(config: &Value, text: &str) -> Vec<Value> {
    if text.trim().is_empty() {
        return vec![];
    }
    let order = crate::config::get_plugin_order(config);
    let plugins_cfg = config.get("plugins");
    get_plugins_metadata(&order)
        .into_iter()
        .filter(|p| {
            let id = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let enabled = plugins_cfg
                .and_then(|pc| pc.get(id))
                .and_then(|item| item.get("enabled"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            enabled && is_plugin_applicable(id, text)
        })
        .collect()
}

fn get_str<'a>(cfg: &'a Value, key: &str) -> &'a str {
    cfg.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("")
}

#[derive(Clone)]
struct BingAuth {
    ig: String,
    key: String,
    token: String,
    cookie: String,
    expire_at: Instant,
}

static BING_AUTH_CACHE: OnceLock<Mutex<Option<BingAuth>>> = OnceLock::new();

fn bing_cache() -> &'static Mutex<Option<BingAuth>> {
    BING_AUTH_CACHE.get_or_init(|| Mutex::new(None))
}

pub async fn translate_plugin<F>(
    plugin_id: &str,
    text: &str,
    from: &str,
    to: &str,
    tone: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
    on_chunk: Option<F>,
) -> Result<Value, String>
where
    F: Fn(&str, &str) + Send + Sync,
{
    match plugin_id {
        "dict_free" => translate_dict_free(text, proxy_url).await,
        "ai_llm" => translate_ai_llm(text, from, to, tone, plugin_cfg, proxy_url, on_chunk).await,
        "bing_free" => translate_bing_free(text, from, to, proxy_url).await,
        "google_free" => translate_google_free(text, from, to, plugin_cfg, proxy_url).await,
        "niutrans" => translate_niutrans(text, from, to, plugin_cfg, proxy_url).await,
        "caiyun" => translate_caiyun(text, from, to, plugin_cfg, proxy_url).await,
        "tencent" => translate_tencent(text, from, to, plugin_cfg, proxy_url).await,
        "volcengine" => translate_volcengine(text, from, to, plugin_cfg, proxy_url).await,
        "aliyun" => translate_aliyun(text, from, to, plugin_cfg, proxy_url).await,
        "deepl" => translate_deepl(text, from, to, plugin_cfg, proxy_url).await,
        "baidu" => translate_baidu(text, from, to, plugin_cfg, proxy_url).await,
        "youdao" => translate_youdao(text, from, to, plugin_cfg, proxy_url).await,
        _ => Err(format!("未知翻译插件: {}", plugin_id)),
    }
}

async fn translate_dict_free(text: &str, proxy_url: &str) -> Result<Value, String> {
    let word = text.trim();
    if !is_single_english_word(word) {
        return Ok(json!({ "skipped": true }));
    }
    let t0 = Instant::now();
    let client = build_http_client(proxy_url, Duration::from_secs(10))?;

    let mut dict = query_youdao_dict(&client, word).await.ok().flatten();
    if dict.is_none() {
        dict = query_free_dictionary(&client, word).await.ok().flatten();
    }
    let Some(dict_val) = dict else {
        return Ok(json!({ "skipped": true }));
    };

    let summary = dict_val
        .get("meanings")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let pos = m.get("pos").and_then(|v| v.as_str()).unwrap_or("");
                    let def = m.get("def").and_then(|v| v.as_str()).unwrap_or("");
                    if def.is_empty() {
                        None
                    } else {
                        Some(format!("{} {}", pos, def))
                    }
                })
                .collect::<Vec<_>>()
                .join("；")
        })
        .unwrap_or_default();

    Ok(json!({
        "text": summary,
        "dict": dict_val,
        "detectedLang": "en",
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn query_youdao_dict(client: &Client, word: &str) -> Result<Option<Value>, String> {
    static RE_POS: OnceLock<Regex> = OnceLock::new();
    static RE_TAG: OnceLock<Regex> = OnceLock::new();
    let re_pos = RE_POS.get_or_init(|| Regex::new(r"^([a-zA-Z]+\.)\s*(.+)$").unwrap());
    let re_tag = RE_TAG.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());

    let encoded = url::form_urlencoded::byte_serialize(word.as_bytes()).collect::<String>();
    let url = format!("https://dict.youdao.com/jsonapi?q={}&le=en", encoded);
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("有道词典 HTTP {}", resp.status().as_u16()));
    }
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(ec_word) = data.pointer("/ec/word/0") else {
        return Ok(None);
    };

    let mut meanings = Vec::new();
    if let Some(trs) = ec_word.get("trs").and_then(|v| v.as_array()) {
        for tr_obj in trs.iter().take(6) {
            if let Some(raw_line) = tr_obj.pointer("/tr/0/l/i/0").and_then(|v| v.as_str()) {
                if let Some(cap) = re_pos.captures(raw_line) {
                    meanings.push(json!({
                        "pos": cap.get(1).map(|m| m.as_str()).unwrap_or(""),
                        "def": cap.get(2).map(|m| m.as_str()).unwrap_or("")
                    }));
                } else {
                    meanings.push(json!({ "pos": "释义", "def": raw_line }));
                }
            }
        }
    }

    let mut example_en = String::new();
    let mut example_zh = String::new();
    if let Some(pair) = data.pointer("/blng_sents_part/sentence-pair/0") {
        if let Some(s) = pair.get("sentence").and_then(|v| v.as_str()) {
            example_en = re_tag.replace_all(s, "").to_string();
        }
        if let Some(s) = pair.get("sentence-translation").and_then(|v| v.as_str()) {
            example_zh = re_tag.replace_all(s, "").to_string();
        }
    }

    let mut synonyms = Vec::new();
    if let Some(groups) = data.pointer("/syno/synos").and_then(|v| v.as_array()) {
        for g in groups {
            if let Some(ws) = g.pointer("/syno/ws").and_then(|v| v.as_array()) {
                for w in ws {
                    if let Some(s) = w.get("w").and_then(|v| v.as_str()) {
                        let ss = s.to_string();
                        if synonyms.len() < 6 && !synonyms.contains(&ss) {
                            synonyms.push(ss);
                        }
                    }
                }
            }
        }
    }

    let mut forms = Vec::new();
    if let Some(wfs) = ec_word.get("wfs").and_then(|v| v.as_array()) {
        for item in wfs {
            if let (Some(n), Some(v)) = (
                item.pointer("/wf/name").and_then(|x| x.as_str()),
                item.pointer("/wf/value").and_then(|x| x.as_str()),
            ) {
                forms.push(format!("{}: {}", n, v));
            }
        }
    }

    let ret_word = ec_word
        .pointer("/return-phrase/l/i")
        .and_then(|v| v.as_str())
        .unwrap_or(word);
    let us = ec_word
        .get("usphone")
        .and_then(|v| v.as_str())
        .map(|s| format!("/{}/", s))
        .unwrap_or_default();
    let uk = ec_word
        .get("ukphone")
        .and_then(|v| v.as_str())
        .map(|s| format!("/{}/", s))
        .unwrap_or_default();

    Ok(Some(json!({
        "word": ret_word,
        "us": us,
        "uk": uk,
        "usAudio": format!("https://dict.youdao.com/dictvoice?audio={}&type=2", encoded),
        "ukAudio": format!("https://dict.youdao.com/dictvoice?audio={}&type=1", encoded),
        "meanings": meanings,
        "exampleEn": example_en,
        "exampleZh": example_zh,
        "synonyms": synonyms,
        "forms": forms
    })))
}

async fn query_free_dictionary(client: &Client, word: &str) -> Result<Option<Value>, String> {
    let encoded = url::form_urlencoded::byte_serialize(word.as_bytes()).collect::<String>();
    let url = format!("https://api.dictionaryapi.dev/api/v2/entries/en/{}", encoded);
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let arr: Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(entry) = arr.as_array().and_then(|a| a.first()) else {
        return Ok(None);
    };

    let phonetic = entry
        .get("phonetic")
        .and_then(|v| v.as_str())
        .or_else(|| {
            entry
                .get("phonetics")
                .and_then(|v| v.as_array())
                .and_then(|ps| {
                    ps.iter()
                        .find_map(|p| p.get("text").and_then(|t| t.as_str()))
                })
        })
        .unwrap_or("");

    let mut meanings = Vec::new();
    let mut example_en = String::new();
    let mut synonyms = Vec::new();
    if let Some(ms) = entry.get("meanings").and_then(|v| v.as_array()) {
        for m in ms.iter().take(4) {
            if let Some(def0) = m.pointer("/definitions/0") {
                meanings.push(json!({
                    "pos": m.get("partOfSpeech").and_then(|v| v.as_str()).unwrap_or(""),
                    "def": def0.get("definition").and_then(|v| v.as_str()).unwrap_or("")
                }));
                if example_en.is_empty() {
                    if let Some(ex) = def0.get("example").and_then(|v| v.as_str()) {
                        example_en = ex.to_string();
                    }
                }
            }
            if let Some(syns) = m.get("synonyms").and_then(|v| v.as_array()) {
                for s in syns {
                    if let Some(ss) = s.as_str() {
                        let s_own = ss.to_string();
                        if synonyms.len() < 6 && !synonyms.contains(&s_own) {
                            synonyms.push(s_own);
                        }
                    }
                }
            }
        }
    }

    Ok(Some(json!({
        "word": entry.get("word").and_then(|v| v.as_str()).unwrap_or(word),
        "us": phonetic,
        "uk": phonetic,
        "meanings": meanings,
        "exampleEn": example_en,
        "exampleZh": "",
        "synonyms": synonyms,
        "forms": []
    })))
}

fn lang_name_zh(code: &str) -> &'static str {
    match code {
        "zh" => "简体中文",
        "zh-tw" => "繁体中文",
        "en" => "英语 (English)",
        "ja" => "日语 (日本語)",
        "ko" => "韩语 (한국어)",
        "fr" => "法语 (Français)",
        "de" => "德语 (Deutsch)",
        "es" => "西班牙语 (Español)",
        "ru" => "俄语 (Русский)",
        _ => "自动识别原语言",
    }
}

fn read_ai_line(line: &[u8], full: &mut String, cb: &impl Fn(&str, &str)) -> Result<bool, String> {
    let line = std::str::from_utf8(line).map_err(|e| format!("AI 响应编码异常: {e}"))?.trim();
    let payload = match line.strip_prefix("data:") {
        Some(data) => data.trim(),
        None if line.starts_with('{') => line,
        None => return Ok(false),
    };
    if payload == "[DONE]" { return Ok(true); }
    if payload.is_empty() { return Ok(false); }
    let data: Value = serde_json::from_str(payload).map_err(|e| format!("AI 响应格式异常: {e}"))?;
    if let Some(err) = data.pointer("/error/message").and_then(Value::as_str) {
        return Err(err.to_owned());
    }
    if let Some(delta) = data.pointer("/choices/0/delta/content")
        .or_else(|| data.pointer("/choices/0/message/content")).and_then(Value::as_str).filter(|s| !s.is_empty()) {
        full.push_str(delta);
        cb(delta, full);
    }
    Ok(false)
}

#[test]
fn ai_stream_and_json_content() {
    let mut output = String::new();
    for line in [r#"data: {"choices":[{"delta":{"content":"翻"}}]}"#, r#"{"choices":[{"message":{"content":"译"}}]}"#] {
        assert!(!read_ai_line(line.as_bytes(), &mut output, &|_, _| {}).unwrap());
    }
    assert!(read_ai_line(b"data: [DONE]", &mut output, &|_, _| {}).unwrap());
    assert_eq!(output, "翻译");
}

async fn translate_ai_llm<F>(
    text: &str,
    from: &str,
    to: &str,
    tone: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
    on_chunk: Option<F>,
) -> Result<Value, String>
where
    F: Fn(&str, &str) + Send + Sync,
{
    let t0 = Instant::now();
    let base_url = {
        let s = get_str(plugin_cfg, "baseUrl");
        if s.is_empty() {
            "https://api.deepseek.com/v1"
        } else {
            s
        }
    }
    .trim_end_matches('/');
    let api_key = get_str(plugin_cfg, "apiKey");
    let model = {
        let s = get_str(plugin_cfg, "model");
        if s.is_empty() {
            "deepseek-chat"
        } else {
            s
        }
    };
    let is_local = base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("https://127.0.0.1")
        || base_url.starts_with("https://localhost");

    if api_key.is_empty() && !is_local {
        return Err("请先在右上角「插件设置」中填写 AI 模型的 API Key".to_string());
    }

    let tone_guide = match tone {
        "academic" => "译文采用严谨、书面化的学术论文与专业文档风格，术语精准。",
        "casual" => "译文采用轻松、地道、贴近日常对话的口语化风格。",
        _ => "译文自然地道、忠实原意、符合目标语言的母语表达习惯。",
    };

    let system_prompt = format!(
        "你是一位顶级专业翻译与语言顾问。\n任务：将用户输入从「{}」翻译为「{}」。\n风格要求：{}\n输出格式严格遵守：直接输出译文本身；如果原文包含关键术语、典故、习语或容易误解的语法点，另起一行输出 `---NOTE---` 后用 1~2 句简明中文给出语境小贴士；若无需解释则不要输出 `---NOTE---`。不要输出任何多余客套话。",
        lang_name_zh(from),
        lang_name_zh(to),
        tone_guide
    );

    let endpoint = if base_url.ends_with("/chat/completions") {
        base_url.to_string()
    } else {
        format!("{}/chat/completions", base_url)
    };

    let use_stream = on_chunk.is_some();
    let client = build_http_client(proxy_url, Duration::from_secs(45))?;
    let mut req = client.post(&endpoint).header("Content-Type", "application/json");
    if !api_key.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", api_key));
    }

    let resp = req
        .json(&json!({
            "model": model,
            "temperature": 0.25,
            "stream": use_stream,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": text }
            ]
        }))
        .send()
        .await
        .map_err(|e| format!("AI 请求失败: {}", e))?;

    let status = resp.status();
    if !status.is_success() {
        let body_text = resp.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&body_text)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .or_else(|| v.get("message"))
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| body_text.chars().take(140).collect());
        return Err(format!(
            "AI 接口错误 (HTTP {}){}",
            status.as_u16(),
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {}", detail)
            }
        ));
    }

    let mut full_content = String::new();
    if let Some(cb) = on_chunk {
        let mut stream = resp.bytes_stream();
        let mut buf = Vec::new();
        let mut finished = false;
        while let Some(item) = stream.next().await {
            let chunk = item.map_err(|e| format!("AI 流读取失败: {}", e))?;
            buf.extend_from_slice(&chunk);
            let mut consumed = 0;
            while let Some(nl) = buf[consumed..].iter().position(|b| *b == b'\n') {
                let line = &buf[consumed..consumed + nl];
                if line.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{') {
                    break; // Some compatible endpoints send pretty-printed JSON even with stream=true.
                }
                consumed += nl + 1;
                if read_ai_line(line, &mut full_content, &cb)? {
                    finished = true;
                    break;
                }
            }
            if finished { break; }
            buf.drain(..consumed);
        }
        if !finished && !buf.is_empty() {
            read_ai_line(&buf, &mut full_content, &cb)?;
        }
    } else {
        let data: Value = resp.json().await.map_err(|e| e.to_string())?;
        full_content = data.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").to_owned();
    }
    if full_content.trim().is_empty() {
        return Err("AI 接口未返回译文，请检查模型和接口格式".into());
    }

    let (main_text, note_part) = match full_content.split_once("---NOTE---") {
        Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
        None => (full_content.trim().to_string(), String::new()),
    };

    Ok(json!({
        "text": main_text,
        "note": note_part,
        "model": model,
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn get_bing_auth(client: &Client) -> Result<BingAuth, String> {
    if let Some(cached) = bing_cache().lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if Instant::now() < cached.expire_at {
            return Ok(cached);
        }
    }

    let resp = client
        .get("https://cn.bing.com/translator")
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .send()
        .await
        .map_err(|e| format!("无法访问 Bing 翻译页面: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("无法访问 Bing 翻译页面 (HTTP {})", resp.status().as_u16()));
    }

    let cookie = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next())
        .collect::<Vec<_>>()
        .join("; ");

    let html = resp.text().await.unwrap_or_default();
    static RE_IG: OnceLock<Regex> = OnceLock::new();
    static RE_PARAMS: OnceLock<Regex> = OnceLock::new();
    let re_ig = RE_IG.get_or_init(|| Regex::new(r#"IG:"([A-Za-z0-9]+)""#).unwrap());
    let re_params = RE_PARAMS.get_or_init(|| {
        Regex::new(r#"params_AbusePreventionHelper\s*=\s*\[(\d+),"([^"]+)",(\d+)\]"#).unwrap()
    });

    let ig = re_ig
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| "未能解析 Bing 翻译会话令牌，建议在「插件设置」中启用其它引擎".to_string())?;
    let p_cap = re_params
        .captures(&html)
        .ok_or_else(|| "未能解析 Bing 翻译会话令牌，建议在「插件设置」中启用其它引擎".to_string())?;

    let key = p_cap.get(1).unwrap().as_str().to_string();
    let token = p_cap.get(2).unwrap().as_str().to_string();
    let ttl_ms = p_cap
        .get(3)
        .and_then(|m| m.as_str().parse::<u64>().ok())
        .unwrap_or(1_800_000)
        .min(15 * 60 * 1000);

    let auth = BingAuth {
        ig,
        key,
        token,
        cookie,
        expire_at: Instant::now() + Duration::from_millis(ttl_ms),
    };
    *bing_cache().lock().unwrap_or_else(|e| e.into_inner()) = Some(auth.clone());
    Ok(auth)
}

fn bing_lang(code: &str) -> &'static str {
    match code {
        "zh" => "zh-Hans",
        "zh-tw" => "zh-Hant",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto-detect",
    }
}

async fn translate_bing_free(
    text: &str,
    from: &str,
    to: &str,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let auth = get_bing_auth(&client).await?;
    let from_lang = bing_lang(from);
    let to_lang = if to == "auto" { "zh-Hans" } else { bing_lang(to) };

    let url = format!(
        "https://cn.bing.com/ttranslatev3?isVertical=1&&IG={}&IID=translator.5028",
        auth.ig
    );
    let mut req = client
        .post(&url)
        .header("Origin", "https://cn.bing.com")
        .header("Referer", "https://cn.bing.com/translator")
        .form(&[
            ("fromLang", from_lang),
            ("text", text),
            ("to", to_lang),
            ("token", auth.token.as_str()),
            ("key", auth.key.as_str()),
            ("tryFetchingGenderDebiasedTranslations", "true"),
        ]);
    if !auth.cookie.is_empty() {
        req = req.header("Cookie", auth.cookie);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("微软 Bing 翻译失败: {}", e))?;
    if !resp.status().is_success() {
        *bing_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err(format!("微软 Bing 翻译失败 (HTTP {})", resp.status().as_u16()));
    }

    let data: Value = resp.json().await.map_err(|_| {
        *bing_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
        "Bing 返回格式异常，请重试或配置其它 AppKey 插件".to_string()
    })?;
    let Some(item) = data.as_array().and_then(|a| a.first()) else {
        *bing_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err("Bing 返回格式异常，请重试或配置其它 AppKey 插件".to_string());
    };

    Ok(json!({
        "text": item.pointer("/translations/0/text").and_then(|v| v.as_str()).unwrap_or(""),
        "detectedLang": item.pointer("/detectedLanguage/language").and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

fn google_lang(code: &str) -> &'static str {
    match code {
        "zh" => "zh-CN",
        "zh-tw" => "zh-TW",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto",
    }
}

async fn translate_google_free(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let host_raw = get_str(plugin_cfg, "mirrorHost");
    let host = if host_raw.is_empty() {
        "translate.googleapis.com"
    } else {
        host_raw
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower.starts_with("127.")
        || host_lower == "localhost"
        || host_lower.starts_with("localhost:")
        || host_lower.starts_with("[::1]")
    {
        return Err(format!(
            "接口域名不应填写本地代理地址 ({})，请改填到插件页顶部「网络代理」，这里留空或填 translate.googleapis.com",
            host
        ));
    }
    let sl = google_lang(from);
    let tl = if to == "auto" {
        "zh-CN"
    } else {
        google_lang(to)
    };
    let client = build_http_client(proxy_url, Duration::from_secs(10))?;

    let mut last_err = String::new();
    for g_client in ["at", "gtx"] {
        let res = client
            .get(format!("https://{}/translate_a/single", host))
            .query(&[
                ("client", g_client),
                ("sl", sl),
                ("tl", tl),
                ("dt", "t"),
                ("q", text),
            ])
            .send()
            .await;
        match res {
            Ok(resp) if resp.status().is_success() => {
                let data: Value = resp.json().await.map_err(|e| e.to_string())?;
                let translated = data
                    .get(0)
                    .and_then(|v| v.as_array())
                    .map(|segs| {
                        segs.iter()
                            .filter_map(|s| s.get(0).and_then(|x| x.as_str()))
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                let detected = data.get(2).and_then(|v| v.as_str()).unwrap_or("");
                return Ok(json!({
                    "text": translated,
                    "detectedLang": detected,
                    "latencyMs": t0.elapsed().as_millis() as u64
                }));
            }
            Ok(resp) => {
                let status = resp.status().as_u16();
                last_err = if status == 429 {
                    "Google 翻译触发频率限制 (HTTP 429)，建议切换代理节点或稍后再试".to_string()
                } else {
                    format!(
                        "Google 翻译请求失败 (HTTP {})，可检查代理设置",
                        status
                    )
                };
            }
            Err(e) => {
                last_err = format!("Google 翻译请求失败: {}", e);
            }
        }
    }

    Err(if last_err.is_empty() {
        "Google 翻译暂时不可用，请检查网络或代理设置".to_string()
    } else {
        last_err
    })
}

async fn translate_niutrans(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let api_key = get_str(plugin_cfg, "apiKey");
    if api_key.is_empty() {
        return Err("请先在「插件 / Key」中填写小牛翻译 API Key".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh",
        "zh-tw" => "cht",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto",
    };
    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post("https://api.niutrans.com/NiuTransServer/translation")
        .json(&json!({
            "from": map(from),
            "to": if to == "auto" { "zh" } else { map(to) },
            "apikey": api_key,
            "src_text": text
        }))
        .send()
        .await
        .map_err(|e| format!("小牛翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(code) = data.get("error_code").and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    }) {
        if !code.is_empty() && code != "0" {
            let msg = data
                .get("error_msg")
                .and_then(|v| v.as_str())
                .unwrap_or("请检查 API Key");
            return Err(format!("小牛翻译错误 ({}): {}", code, msg));
        }
    }
    Ok(json!({
        "text": data.get("tgt_text").and_then(|v| v.as_str()).unwrap_or("").trim(),
        "detectedLang": data.get("from").and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_caiyun(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let token = get_str(plugin_cfg, "token");
    if token.is_empty() {
        return Err("请先在「插件 / Key」中填写彩云小译 Token".to_string());
    }
    let src = match from {
        "zh" | "zh-tw" => "zh",
        "en" => "en",
        "ja" => "ja",
        _ => "auto",
    };
    let dst = match to {
        "zh" | "zh-tw" => "zh",
        "en" => "en",
        "ja" => "ja",
        _ => return Err("彩云小译目前仅支持中、英、日互译".to_string()),
    };
    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post("https://api.interpreter.caiyunai.com/v1/translator")
        .header("x-authorization", format!("token {}", token))
        .json(&json!({
            "source": text.split('\n').collect::<Vec<_>>(),
            "trans_type": format!("{}2{}", src, dst),
            "request_id": format!("poptrans_{}", Utc::now().timestamp_millis()),
            "detect": src == "auto"
        }))
        .send()
        .await
        .map_err(|e| format!("彩云小译请求失败: {}", e))?;
    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "彩云小译请求失败 (HTTP {}): {}",
            status.as_u16(),
            body_text.chars().take(100).collect::<String>()
        ));
    }
    let data: Value = serde_json::from_str(&body_text).map_err(|e| e.to_string())?;
    let target = match data.get("target") {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    Ok(json!({
        "text": target.trim(),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_tencent(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let secret_id = get_str(plugin_cfg, "secretId");
    let secret_key = get_str(plugin_cfg, "secretKey");
    let region = {
        let r = get_str(plugin_cfg, "region");
        if r.is_empty() {
            "ap-beijing"
        } else {
            r
        }
    };
    if secret_id.is_empty() || secret_key.is_empty() {
        return Err("请先在「插件 / Key」中填写腾讯翻译君的 SecretId 和 SecretKey".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh",
        "zh-tw" => "zh-TW",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto",
    };

    let host = "tmt.tencentcloudapi.com";
    let service = "tmt";
    let action = "TextTranslate";
    let version = "2018-03-21";
    let now = Utc::now();
    let timestamp = now.timestamp();
    let date = now.format("%Y-%m-%d").to_string();

    let payload = serde_json::to_string(&json!({
        "SourceText": text,
        "Source": map(from),
        "Target": if to == "auto" { "zh" } else { map(to) },
        "ProjectId": 0
    }))
    .unwrap();

    let canonical_headers = format!(
        "content-type:application/json; charset=utf-8\nhost:{}\nx-tc-action:{}\n",
        host,
        action.to_lowercase()
    );
    let signed_headers = "content-type;host;x-tc-action";
    let canonical_request = format!(
        "POST\n/\n\n{}\n{}\n{}",
        canonical_headers,
        signed_headers,
        sha256_hex(&payload)
    );
    let credential_scope = format!("{}/{}/tc3_request", date, service);
    let string_to_sign = format!(
        "TC3-HMAC-SHA256\n{}\n{}\n{}",
        timestamp,
        credential_scope,
        sha256_hex(&canonical_request)
    );
    let secret_date = hmac_sha256_bytes(format!("TC3{}", secret_key).as_bytes(), date.as_bytes());
    let secret_service = hmac_sha256_bytes(&secret_date, service.as_bytes());
    let secret_signing = hmac_sha256_bytes(&secret_service, b"tc3_request");
    let signature = hex::encode(hmac_sha256_bytes(&secret_signing, string_to_sign.as_bytes()));
    let authorization = format!(
        "TC3-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        secret_id, credential_scope, signed_headers, signature
    );

    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post(format!("https://{}/", host))
        .header("Authorization", authorization)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Host", host)
        .header("X-TC-Action", action)
        .header("X-TC-Timestamp", timestamp.to_string())
        .header("X-TC-Version", version)
        .header("X-TC-Region", region)
        .body(payload)
        .send()
        .await
        .map_err(|e| format!("腾讯翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(err) = data.pointer("/Response/Error") {
        let code = err.get("Code").and_then(|v| v.as_str()).unwrap_or("");
        let msg = err.get("Message").and_then(|v| v.as_str()).unwrap_or("");
        return Err(format!("腾讯翻译错误 ({}): {}", code, msg));
    }
    Ok(json!({
        "text": data.pointer("/Response/TargetText").and_then(|v| v.as_str()).unwrap_or(""),
        "detectedLang": data.pointer("/Response/Source").and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_volcengine(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let ak = get_str(plugin_cfg, "accessKeyId");
    let sk = get_str(plugin_cfg, "secretAccessKey");
    if ak.is_empty() || sk.is_empty() {
        return Err("请先在「插件 / Key」中填写火山翻译的 Access Key ID 和 Secret Access Key".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh",
        "zh-tw" => "zh-Hant",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "",
    };

    let host = "translate.volcengineapi.com";
    let service = "translate";
    let region = "cn-north-1";
    let query = "Action=TranslateText&Version=2020-06-01";

    let mut body_obj = json!({
        "TargetLanguage": if to == "auto" { "zh" } else { let m = map(to); if m.is_empty() { "zh" } else { m } },
        "TextList": [text]
    });
    let src_mapped = map(from);
    if !src_mapped.is_empty() {
        body_obj["SourceLanguage"] = Value::String(src_mapped.to_string());
    }
    let payload = serde_json::to_string(&body_obj).unwrap();

    let now = Utc::now();
    let x_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let short_date = now.format("%Y%m%d").to_string();
    let body_hash = sha256_hex(&payload);
    let signed_headers = "content-type;host;x-content-sha256;x-date";
    let canonical_headers = format!(
        "content-type:application/json\nhost:{}\nx-content-sha256:{}\nx-date:{}\n",
        host, body_hash, x_date
    );
    let canonical_request = format!(
        "POST\n/\n{}\n{}\n{}\n{}",
        query, canonical_headers, signed_headers, body_hash
    );
    let credential_scope = format!("{}/{}/{}/request", short_date, region, service);
    let string_to_sign = format!(
        "HMAC-SHA256\n{}\n{}\n{}",
        x_date,
        credential_scope,
        sha256_hex(&canonical_request)
    );
    let k_date = hmac_sha256_bytes(sk.as_bytes(), short_date.as_bytes());
    let k_region = hmac_sha256_bytes(&k_date, region.as_bytes());
    let k_service = hmac_sha256_bytes(&k_region, service.as_bytes());
    let k_signing = hmac_sha256_bytes(&k_service, b"request");
    let signature = hex::encode(hmac_sha256_bytes(&k_signing, string_to_sign.as_bytes()));
    let authorization = format!(
        "HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
        ak, credential_scope, signed_headers, signature
    );

    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post(format!("https://{}/?{}", host, query))
        .header("Content-Type", "application/json")
        .header("Host", host)
        .header("X-Date", x_date)
        .header("X-Content-Sha256", body_hash)
        .header("Authorization", authorization)
        .body(payload)
        .send()
        .await
        .map_err(|e| format!("火山翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(err) = data.pointer("/ResponseMetadata/Error") {
        let msg = err
            .get("Message")
            .or_else(|| err.get("Code"))
            .and_then(|v| v.as_str())
            .unwrap_or("未知错误");
        return Err(format!("火山翻译错误: {}", msg));
    }
    let first = data.pointer("/TranslationList/0");
    Ok(json!({
        "text": first.and_then(|f| f.get("Translation")).and_then(|v| v.as_str()).unwrap_or(""),
        "detectedLang": first.and_then(|f| f.get("DetectedSourceLanguage")).and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_aliyun(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let ak = get_str(plugin_cfg, "accessKeyId");
    let sk = get_str(plugin_cfg, "accessKeySecret");
    if ak.is_empty() || sk.is_empty() {
        return Err("请先在「插件 / Key」中填写阿里云 AccessKey ID 和 AccessKey Secret".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh",
        "zh-tw" => "zh-tw",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto",
    };

    let now = Utc::now();
    let nonce = format!("{}_{}", now.timestamp_millis(), now.timestamp_subsec_nanos());
    let timestamp = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let mut params = vec![
        ("AccessKeyId", ak.to_string()),
        ("Action", "TranslateGeneral".to_string()),
        ("Format", "JSON".to_string()),
        ("FormatType", "text".to_string()),
        ("Scene", "general".to_string()),
        ("SignatureMethod", "HMAC-SHA1".to_string()),
        ("SignatureNonce", nonce),
        ("SignatureVersion", "1.0".to_string()),
        ("SourceLanguage", map(from).to_string()),
        ("SourceText", text.to_string()),
        (
            "TargetLanguage",
            if to == "auto" { "zh" } else { map(to) }.to_string(),
        ),
        ("Timestamp", timestamp),
        ("Version", "2018-10-12".to_string()),
    ];
    params.sort_by(|a, b| a.0.cmp(b.0));

    let canonical_query = params
        .iter()
        .map(|(k, v)| format!("{}={}", aliyun_percent_encode(k), aliyun_percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let string_to_sign = format!(
        "POST&{}&{}",
        aliyun_percent_encode("/"),
        aliyun_percent_encode(&canonical_query)
    );
    let signature = hmac_sha1_base64(format!("{}&", sk).as_bytes(), string_to_sign.as_bytes());
    let body = format!("{}&Signature={}", canonical_query, aliyun_percent_encode(&signature));

    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post("https://mt.cn-hangzhou.aliyuncs.com/")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("阿里云翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(code) = data.get("Code").and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    }) {
        if code != "200" {
            let msg = data
                .get("Message")
                .and_then(|v| v.as_str())
                .unwrap_or("请检查 AK/SK 与权限");
            return Err(format!("阿里云翻译错误 ({}): {}", code, msg));
        }
    }
    Ok(json!({
        "text": data.pointer("/Data/Translated").and_then(|v| v.as_str()).unwrap_or(""),
        "detectedLang": data.pointer("/Data/DetectedLanguage").and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_deepl(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let api_key = get_str(plugin_cfg, "apiKey");
    let custom_url = get_str(plugin_cfg, "customUrl");
    let map = |c: &str| match c {
        "zh" => "ZH",
        "zh-tw" => "ZH-HANT",
        "en" => "EN",
        "ja" => "JA",
        "ko" => "KO",
        "fr" => "FR",
        "de" => "DE",
        "es" => "ES",
        "ru" => "RU",
        _ => "",
    };
    let target_lang = {
        let m = map(to);
        if m.is_empty() { "ZH" } else { m }
    };
    let source_lang = map(from);
    let client = build_http_client(proxy_url, Duration::from_secs(15))?;

    if !custom_url.is_empty() {
        let mut req = client.post(custom_url).header("Content-Type", "application/json");
        if !api_key.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", api_key));
        }
        let resp = req
            .json(&json!({
                "text": text,
                "source_lang": if source_lang.is_empty() { "auto" } else { source_lang },
                "target_lang": target_lang
            }))
            .send()
            .await
            .map_err(|e| format!("DeepLX 请求失败: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("DeepLX 请求失败 (HTTP {})", resp.status().as_u16()));
        }
        let data: Value = resp.json().await.map_err(|e| e.to_string())?;
        let out_text = data
            .get("data")
            .and_then(|v| v.as_str())
            .or_else(|| data.pointer("/translations/0/text").and_then(|v| v.as_str()))
            .unwrap_or("");
        return Ok(json!({
            "text": out_text,
            "detectedLang": data.get("source_lang").and_then(|v| v.as_str()).unwrap_or(""),
            "latencyMs": t0.elapsed().as_millis() as u64
        }));
    }

    if api_key.is_empty() {
        return Err("请先在「插件设置」中填写 DeepL Auth Key 或 DeepLX 地址".to_string());
    }
    let url = if api_key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate"
    } else {
        "https://api.deepl.com/v2/translate"
    };
    let mut body = json!({
        "text": [text],
        "target_lang": target_lang
    });
    if !source_lang.is_empty() {
        body["source_lang"] = Value::String(source_lang.to_string());
    }
    let resp = client
        .post(url)
        .header("Authorization", format!("DeepL-Auth-Key {}", api_key))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("DeepL API 请求失败: {}", e))?;
    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "DeepL API 错误 (HTTP {}): {}",
            status.as_u16(),
            body_text.chars().take(120).collect::<String>()
        ));
    }
    let data: Value = serde_json::from_str(&body_text).map_err(|e| e.to_string())?;
    let first = data.pointer("/translations/0");
    Ok(json!({
        "text": first.and_then(|f| f.get("text")).and_then(|v| v.as_str()).unwrap_or(""),
        "detectedLang": first.and_then(|f| f.get("detected_source_language")).and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_baidu(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let app_id = get_str(plugin_cfg, "appId");
    let app_key = get_str(plugin_cfg, "appKey");
    if app_id.is_empty() || app_key.is_empty() {
        return Err("请先在「插件设置」中填写百度翻译的 APP ID 和密钥".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh",
        "zh-tw" => "cht",
        "en" => "en",
        "ja" => "jp",
        "ko" => "kor",
        "fr" => "fra",
        "de" => "de",
        "es" => "spa",
        "ru" => "ru",
        _ => "auto",
    };
    let salt = Utc::now().timestamp_millis().to_string();
    let sign = md5_hex(&format!("{}{}{}{}", app_id, text, salt, app_key));

    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post("https://fanyi-api.baidu.com/api/trans/vip/translate")
        .form(&[
            ("q", text),
            ("from", map(from)),
            ("to", if to == "auto" { "zh" } else { map(to) }),
            ("appid", app_id),
            ("salt", salt.as_str()),
            ("sign", sign.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("百度翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(code) = data.get("error_code").and_then(|v| {
        v.as_str()
            .map(|s| s.to_string())
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    }) {
        if !code.is_empty() {
            let msg = data
                .get("error_msg")
                .and_then(|v| v.as_str())
                .unwrap_or("请检查 APP ID 与密钥");
            return Err(format!("百度翻译错误 ({}): {}", code, msg));
        }
    }
    let translated = data
        .get("trans_result")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("dst").and_then(|d| d.as_str()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    Ok(json!({
        "text": translated,
        "detectedLang": data.get("from").and_then(|v| v.as_str()).unwrap_or(""),
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

async fn translate_youdao(
    text: &str,
    from: &str,
    to: &str,
    plugin_cfg: &Value,
    proxy_url: &str,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let app_key = get_str(plugin_cfg, "appKey");
    let app_secret = get_str(plugin_cfg, "appSecret");
    if app_key.is_empty() || app_secret.is_empty() {
        return Err("请先在「插件设置」中填写有道智云的 appKey 和应用密钥".to_string());
    }
    let map = |c: &str| match c {
        "zh" => "zh-CHS",
        "zh-tw" => "zh-CHT",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        _ => "auto",
    };
    let now = Utc::now();
    let salt = format!("{}_{}", now.timestamp_millis(), now.timestamp_subsec_nanos());
    let curtime = now.timestamp().to_string();
    let sign_str = format!(
        "{}{}{}{}{}",
        app_key,
        youdao_truncate_input(text),
        salt,
        curtime,
        app_secret
    );
    let sign = sha256_hex(&sign_str);

    let client = build_http_client(proxy_url, Duration::from_secs(12))?;
    let resp = client
        .post("https://openapi.youdao.com/api")
        .form(&[
            ("q", text),
            ("from", map(from)),
            ("to", if to == "auto" { "zh-CHS" } else { map(to) }),
            ("appKey", app_key),
            ("salt", salt.as_str()),
            ("sign", sign.as_str()),
            ("signType", "v3"),
            ("curtime", curtime.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("有道翻译请求失败: {}", e))?;
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    let err_code = data.get("errorCode").and_then(|v| v.as_str()).unwrap_or("");
    if err_code != "0" {
        return Err(format!(
            "有道翻译错误 (Code {})，请检查 appKey / 密钥或账户余额",
            err_code
        ));
    }
    let translated = data
        .get("translation")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    Ok(json!({
        "text": translated,
        "latencyMs": t0.elapsed().as_millis() as u64
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dict_word_check_works() {
        assert!(is_single_english_word("serendipity"));
        assert!(is_single_english_word("don't"));
        assert!(is_single_english_word("well-known"));
        assert!(!is_single_english_word("hello world"));
        assert!(!is_single_english_word("你好"));
    }

    #[test]
    fn signing_helpers_match_known_vectors() {
        assert_eq!(md5_hex("hello"), "5d41402abc4b2a76b9719d911017c592");
        assert_eq!(
            sha256_hex("hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(
            aliyun_percent_encode("a!b'c(d)e*f~g"),
            "a%21b%27c%28d%29e%2Af~g"
        );
        assert_eq!(youdao_truncate_input("short"), "short");
        assert_eq!(
            youdao_truncate_input("1234567890abcdefghijKLMNO"),
            "123456789025fghijKLMNO"
        );
    }

    #[test]
    fn hmac_sha1_and_sha256_vectors() {
        let sig = hex::encode(hmac_sha256_bytes(b"key", b"The quick brown fox jumps over the lazy dog"));
        assert_eq!(
            sig,
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert_eq!(
            hmac_sha1_base64(b"key", b"The quick brown fox jumps over the lazy dog"),
            "3nybhbi3iqa8ino29wqQcBydtNk="
        );
    }
}
