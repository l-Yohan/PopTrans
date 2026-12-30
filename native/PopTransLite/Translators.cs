using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace PopTransLite
{
    class HttpRes
    {
        public int Status;
        public string Text;
        public WebHeaderCollection Headers;
    }

    static class HttpHelper
    {
        static HttpHelper()
        {
            try { ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12; } catch { }
            try { ServicePointManager.SecurityProtocol |= (SecurityProtocolType)12288; } catch { }
            try
            {
                ServicePointManager.DefaultConnectionLimit = 32;
                ServicePointManager.Expect100Continue = false;
            }
            catch { }
        }

        public static HttpRes Request(
            string url,
            string method = "GET",
            Dictionary<string, string> headers = null,
            string body = null,
            int timeoutMs = 15000,
            string proxyUrl = "",
            Action<string> onLine = null,
            Func<bool> isCancelled = null)
        {
            var req = (HttpWebRequest)WebRequest.Create(url);
            req.Method = method;
            req.Timeout = timeoutMs;
            req.ReadWriteTimeout = timeoutMs;
            req.AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate;
            req.UserAgent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

            if (!string.IsNullOrWhiteSpace(proxyUrl))
            {
                try { req.Proxy = new WebProxy(proxyUrl.Trim()); } catch { }
            }

            if (headers != null)
            {
                foreach (var kv in headers)
                {
                    string k = kv.Key.ToLowerInvariant();
                    if (k == "content-type") req.ContentType = kv.Value;
                    else if (k == "user-agent") req.UserAgent = kv.Value;
                    else if (k == "referer") req.Referer = kv.Value;
                    else if (k == "accept") req.Accept = kv.Value;
                    else if (k == "host") { try { req.Host = kv.Value; } catch { } }
                    else req.Headers[kv.Key] = kv.Value;
                }
            }

            if (body != null && method != "GET")
            {
                byte[] bytes = Encoding.UTF8.GetBytes(body);
                req.ContentLength = bytes.Length;
                using (var s = req.GetRequestStream()) s.Write(bytes, 0, bytes.Length);
            }

            HttpWebResponse resp = null;
            try
            {
                resp = (HttpWebResponse)req.GetResponse();
            }
            catch (WebException ex)
            {
                resp = ex.Response as HttpWebResponse;
                if (resp == null) throw new Exception("网络请求失败: " + ex.Message);
            }

            using (resp)
            using (var stream = resp.GetResponseStream())
            using (var reader = new StreamReader(stream, Encoding.UTF8))
            {
                int status = (int)resp.StatusCode;
                if (onLine != null && status == 200)
                {
                    var sb = new StringBuilder();
                    string line;
                    while ((line = reader.ReadLine()) != null)
                    {
                        if (isCancelled != null && isCancelled()) break;
                        sb.AppendLine(line);
                        onLine(line);
                    }
                    return new HttpRes { Status = status, Text = sb.ToString(), Headers = resp.Headers };
                }
                string text = reader.ReadToEnd();
                return new HttpRes { Status = status, Text = text, Headers = resp.Headers };
            }
        }

        public static string FormEncode(Dictionary<string, string> fields)
        {
            var sb = new StringBuilder();
            bool first = true;
            foreach (var kv in fields)
            {
                if (!first) sb.Append('&');
                first = false;
                sb.Append(Uri.EscapeDataString(kv.Key)).Append('=').Append(Uri.EscapeDataString(kv.Value ?? ""));
            }
            return sb.ToString();
        }
    }

    static class Translators
    {
        static readonly Regex _wordRegex = new Regex(@"^[a-zA-Z][a-zA-Z'\-]{0,30}$", RegexOptions.Compiled);
        static readonly Regex _posRegex = new Regex(@"^([a-z]+\.)\s*(.+)$", RegexOptions.IgnoreCase | RegexOptions.Compiled);
        static readonly Regex _htmlTagRegex = new Regex(@"<[^>]+>", RegexOptions.Compiled);

        static readonly object _bingLock = new object();
        static string _bingIg = "", _bingKey = "", _bingToken = "", _bingCookie = "";
        static long _bingExpireAt = 0;

        static Dictionary<string, object> GuideLink(string label, string url)
        {
            return new Dictionary<string, object> { { "label", label }, { "url", url } };
        }

        static Dictionary<string, object> Guide(string summary, object[] links, string[] steps, string tip = "")
        {
            var d = new Dictionary<string, object>
            {
                { "summary", summary },
                { "links", links ?? new object[0] },
                { "steps", steps ?? new string[0] }
            };
            if (!string.IsNullOrEmpty(tip)) d["tip"] = tip;
            return d;
        }

        public static Dictionary<string, object> AiPresets()
        {
            return new Dictionary<string, object>
            {
                { "deepseek", new Dictionary<string, object> {
                    { "label", "DeepSeek 官方" }, { "baseUrl", "https://api.deepseek.com/v1" }, { "model", "deepseek-chat" }, { "visionModel", "gpt-4o-mini" },
                    { "guide", Guide("性价比极高，中英翻译与长难句语境解析表现优异",
                        new object[] { GuideLink("获取 DeepSeek API Key", "https://platform.deepseek.com/api_keys") },
                        new[] {
                            "点击上方按钮登录 DeepSeek 开放平台",
                            "进入「API keys」页面点击「创建 API key」并复制",
                            "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                            "点击「测试」通过后「保存启用」"
                        },
                        "新创建的 API Key 仅显示一次，请妥善保存。") }
                } },
                { "openai", new Dictionary<string, object> {
                    { "label", "OpenAI (GPT)" }, { "baseUrl", "https://api.openai.com/v1" }, { "model", "gpt-4o-mini" }, { "visionModel", "gpt-4o-mini" },
                    { "guide", Guide("GPT-4o mini 翻译自然且支持视觉 OCR 识别",
                        new object[] { GuideLink("获取 OpenAI API Key", "https://platform.openai.com/api-keys") },
                        new[] {
                            "点击上方按钮登录 OpenAI 平台（国内需配置代理）",
                            "在「API keys」中点击「Create new secret key」并复制",
                            "粘贴到下方 API Key 输入框，如需代理请在顶部填写代理地址",
                            "点击「测试」通过后「保存启用」"
                        },
                        "OpenAI API 按量计费，需在 Billing 中确保有可用余额。") }
                } },
                { "qwen", new Dictionary<string, object> {
                    { "label", "通义千问 (阿里云 DashScope)" }, { "baseUrl", "https://dashscope.aliyuncs.com/compatible-mode/v1" }, { "model", "qwen-plus" }, { "visionModel", "qwen-vl-max" },
                    { "guide", Guide("国内直连极快，新用户通常有百万 Token 免费体验额度",
                        new object[] { GuideLink("前往阿里云百炼拿 Key", "https://bailian.console.aliyun.com/") },
                        new[] {
                            "点击上方按钮登录阿里云百炼（DashScope）控制台",
                            "在右上角头像或左侧「API-KEY」管理页创建并复制 Key",
                            "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                            "点击「测试」通过后「保存启用」"
                        },
                        "视觉 OCR 默认使用 qwen-vl-max，可直接用于 AI 截图识别。") }
                } },
                { "zhipu", new Dictionary<string, object> {
                    { "label", "智谱清言 (BigModel)" }, { "baseUrl", "https://open.bigmodel.cn/api/paas/v4" }, { "model", "glm-4-flash" }, { "visionModel", "glm-4v-flash" },
                    { "guide", Guide("国内直连免代理，glm-4-flash / glm-4v-flash 提供免费调用额度",
                        new object[] { GuideLink("前往智谱开放平台拿 Key", "https://open.bigmodel.cn/usercenter/apikeys") },
                        new[] {
                            "点击上方按钮注册并登录智谱 AI 开放平台",
                            "在「API Keys」页面点击「添加新的 API Key」并复制",
                            "粘贴到下方 API Key 输入框（默认已选免费模型 glm-4-flash）",
                            "点击「测试」通过后「保存启用」"
                        },
                        "glm-4-flash 与视觉模型 glm-4v-flash 均有免费额度，非常适合日常划词与截图 OCR。") }
                } },
                { "moonshot", new Dictionary<string, object> {
                    { "label", "Kimi (Moonshot)" }, { "baseUrl", "https://api.moonshot.cn/v1" }, { "model", "moonshot-v1-8k" }, { "visionModel", "moonshot-v1-8k-vision-preview" },
                    { "guide", Guide("月之暗面官方 API，长上下文与中文润色表达自然",
                        new object[] { GuideLink("前往 Kimi 开放平台拿 Key", "https://platform.moonshot.cn/console/api-keys") },
                        new[] {
                            "点击上方按钮登录 Moonshot AI 开放平台",
                            "在「API Key 管理」中新建并复制你的 Key",
                            "粘贴到下方 API Key 输入框，Base URL 与模型已自动填好",
                            "点击「测试」通过后「保存启用」"
                        },
                        "新用户可先在控制台查看账户体验额度是否已发放。") }
                } },
                { "siliconflow", new Dictionary<string, object> {
                    { "label", "硅基流动 (SiliconFlow)" }, { "baseUrl", "https://api.siliconflow.cn/v1" }, { "model", "deepseek-ai/DeepSeek-V3" }, { "visionModel", "Qwen/Qwen2.5-VL-72B-Instruct" },
                    { "guide", Guide("国内聚合推理平台，直连速度稳定，一个 Key 可调用多款开源大模型",
                        new object[] { GuideLink("前往硅基流动拿 Key", "https://cloud.siliconflow.cn/account/ak") },
                        new[] {
                            "点击上方按钮注册并登录硅基流动控制台",
                            "在「API 密钥」页面新建并复制密钥（sk- 开头）",
                            "粘贴到下方 API Key 输入框，默认使用 DeepSeek-V3",
                            "点击「测试」通过后「保存启用」"
                        },
                        "如需免费模型，可将模型名改为平台标注免费的型号。") }
                } },
                { "gemini", new Dictionary<string, object> {
                    { "label", "Google Gemini (OpenAI 兼容)" }, { "baseUrl", "https://generativelanguage.googleapis.com/v1beta/openai" }, { "model", "gemini-2.5-flash" }, { "visionModel", "gemini-2.5-flash" },
                    { "guide", Guide("Google AI Studio 提供免费层级额度，翻译速度极快且支持视觉 OCR",
                        new object[] { GuideLink("前往 Google AI Studio 拿 Key", "https://aistudio.google.com/apikey") },
                        new[] {
                            "点击上方按钮登录 Google AI Studio（国内需配置代理）",
                            "点击「Create API key」创建并复制密钥",
                            "粘贴到下方 API Key 输入框，并在顶部填写可用代理地址",
                            "点击「测试」通过后「保存启用」"
                        },
                        "Gemini 2.5 Flash 同时支持文本翻译与截图视觉识别。") }
                } },
                { "ollama", new Dictionary<string, object> {
                    { "label", "Ollama 本地模型（免 Key）" }, { "baseUrl", "http://127.0.0.1:11434/v1" }, { "model", "qwen2.5:7b" }, { "visionModel", "llava" },
                    { "guide", Guide("完全离线本地运行，无需 API Key，保护隐私零费用",
                        new object[] { GuideLink("下载 Ollama", "https://ollama.com/download") },
                        new[] {
                            "点击上方按钮下载并安装 Ollama 客户端",
                            "在终端执行 ollama run qwen2.5:7b 拉取并启动本地模型",
                            "API Key 留空即可，确认 Base URL 为 http://127.0.0.1:11434/v1",
                            "点击「测试」通过后「保存启用」"
                        },
                        "若电脑拉取了其他模型，请把「翻译模型名称」改为 ollama list 显示的名称。") }
                } }
            };
        }

        static Dictionary<string, object> Field(string key, string label, string type, string placeholder = "", object options = null)
        {
            var d = new Dictionary<string, object>
            {
                { "key", key }, { "label", label }, { "type", type }, { "placeholder", placeholder }
            };
            if (options != null) d["options"] = options;
            return d;
        }

        public static List<Dictionary<string, object>> GetPluginsMetadata(List<string> pluginOrder)
        {
            var presets = AiPresets();
            var presetOpts = new List<object>();
            foreach (var kv in presets)
            {
                var pd = (Dictionary<string, object>)kv.Value;
                presetOpts.Add(new Dictionary<string, object> { { "value", kv.Key }, { "label", pd["label"] } });
            }

            var list = new List<Dictionary<string, object>>
            {
                new Dictionary<string, object> {
                    { "id", "dict_free" }, { "name", "有道 / 牛津词典" }, { "badge", "单字自动展开" }, { "iconText", "词" }, { "iconClass", "dict" },
                    { "description", "查询单个英文单词时自动激活，展示英/美音标、词性释义、双语例句与近义词" },
                    { "requiresKey", false }, { "wordOnly", true }, { "fields", new object[0] }
                },
                new Dictionary<string, object> {
                    { "id", "ai_llm" }, { "name", "AI 语境翻译 (大模型)" }, { "badge", "AppKey · 流式" }, { "iconText", "AI" }, { "iconClass", "ai" },
                    { "description", "填写 API Key 即可接入 DeepSeek / OpenAI / 通义千问 / 智谱 / Kimi / Gemini / 本地 Ollama，支持流式输出与 AI 视觉 OCR" },
                    { "requiresKey", true }, { "wordOnly", false }, { "presets", presets },
                    { "guide", ((Dictionary<string, object>)presets["deepseek"])["guide"] },
                    { "fields", new object[] {
                        Field("preset", "快速选择厂商预设", "preset", "", presetOpts),
                        Field("apiKey", "API Key (AppKey)", "password", "sk-xxxxxxxxxxxxxxxxxxxx（Ollama 本地可留空）"),
                        Field("baseUrl", "API Base URL", "text", "https://api.deepseek.com/v1"),
                        Field("model", "翻译模型名称", "text", "deepseek-chat / gpt-4o-mini / qwen-plus"),
                        Field("visionModel", "视觉 OCR 模型（用于 AI 截图识别）", "text", "gpt-4o-mini / qwen-vl-max / glm-4v-flash")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "bing_free" }, { "name", "微软 Bing 翻译" }, { "badge", "免 Key · 稳定" }, { "iconText", "Bi" }, { "iconClass", "bing" },
                    { "description", "无需配置 AppKey，国内直连稳定快速，自动检测语种" },
                    { "requiresKey", false }, { "wordOnly", false }, { "fields", new object[0] }
                },
                new Dictionary<string, object> {
                    { "id", "google_free" }, { "name", "Google 翻译" }, { "badge", "免 Key · 多语种" }, { "iconText", "G" }, { "iconClass", "google" },
                    { "description", "无需 AppKey，覆盖 130+ 语种（如网络受限可在插件顶部配置代理或自定义域名）" },
                    { "requiresKey", false }, { "wordOnly", false },
                    { "guide", Guide("免 Key 开箱即用，支持 130+ 语种",
                        new object[0],
                        new[] {
                            "默认无需填写任何配置，直接打开右上角开关即可使用",
                            "如遇国内直连超时，可在插件页顶部「全局代理」填入本地代理地址（如 http://127.0.0.1:7890）",
                            "或者在此填入可用的 Google 翻译反代域名后点「测试」并「保存启用」"
                        },
                        "接口域名仅填主机名（如 translate.googleapis.com），无需带 https://。") },
                    { "fields", new object[] { Field("mirrorHost", "接口域名（可选）", "text", "translate.googleapis.com") } }
                },
                new Dictionary<string, object> {
                    { "id", "niutrans" }, { "name", "小牛翻译 (NiuTrans)" }, { "badge", "API Key · 20万/天免费" }, { "iconText", "牛" }, { "iconClass", "niutrans" },
                    { "description", "国内高口碑翻译引擎，支持 450+ 语种，每天 20 万字符免费额度" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("支持 450+ 语种，每天 20 万字符免费额度，注册简单",
                        new object[] { GuideLink("前往小牛开放平台拿 Key", "https://niutrans.com/") },
                        new[] {
                            "点击上方按钮注册并登录小牛翻译开放平台",
                            "进入右上角「控制台」→「个人中心 / API 应用」",
                            "在「文本翻译 API」栏查看并复制你的 API KEY",
                            "粘贴到下方输入框，点「测试」通过后「保存启用」"
                        },
                        "免费版每天有 20 万字符额度，个人日常划词完全够用。") },
                    { "fields", new object[] { Field("apiKey", "小牛 API Key", "password", "在 niutrans.com 控制台获取") } }
                },
                new Dictionary<string, object> {
                    { "id", "caiyun" }, { "name", "彩云小译 (Caiyun)" }, { "badge", "Token · 中英日地道" }, { "iconText", "彩" }, { "iconClass", "caiyun" },
                    { "description", "经典必装翻译引擎，中/英/日互译流畅自然，国内直连极快" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("中/英/日互译流畅自然，国内直连极快",
                        new object[] { GuideLink("前往彩云控制台拿 Token", "https://dashboard.caiyunapp.com/") },
                        new[] {
                            "点击上方按钮注册并登录彩云科技开放平台，按提示完成开发者信息填写",
                            "在应用管理中创建应用，类型选择「彩云小译 API」",
                            "在左侧「我的令牌 / 令牌列表」中复制你的 Token",
                            "粘贴到下方「彩云小译 Token」输入框，点「测试」通过后「保存启用」"
                        },
                        "彩云小译目前仅支持中、英、日互译。") },
                    { "fields", new object[] { Field("token", "彩云小译 Token", "password", "在 dashboard.caiyunapp.com 获取") } }
                },
                new Dictionary<string, object> {
                    { "id", "tencent" }, { "name", "腾讯翻译君 (TMT)" }, { "badge", "SecretId/Key · 500万/月" }, { "iconText", "腾" }, { "iconClass", "tencent" },
                    { "description", "腾讯云机器翻译官方 API，每月 500 万字符免费额度，响应极快" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("每月 500 万字符免费额度，响应极快（需先开通服务再拿密钥）",
                        new object[] {
                            GuideLink("1. 开通机器翻译", "https://console.cloud.tencent.com/tmt"),
                            GuideLink("2. 获取 API 密钥", "https://console.cloud.tencent.com/cam/capi")
                        },
                        new[] {
                            "登录腾讯云并完成个人实名认证",
                            "点上方「1. 开通机器翻译」，勾选协议免费开通文本翻译服务",
                            "点上方「2. 获取 API 密钥」，新建密钥并复制 SecretId 与 SecretKey（推荐用授予 QcloudTMTFullAccess 权限的子账号）",
                            "粘贴到下方对应输入框，地域默认 ap-beijing 即可，点「测试」通过后「保存启用」"
                        },
                        "超出每月 500 万免费额度后按量计费，可在控制台设置额度告警。") },
                    { "fields", new object[] {
                        Field("secretId", "SecretId", "text", "在腾讯云访问管理 API 密钥处获取"),
                        Field("secretKey", "SecretKey", "password", "填写你的 SecretKey"),
                        Field("region", "地域 Region（默认 ap-beijing）", "text", "ap-beijing / ap-shanghai / ap-guangzhou")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "volcengine" }, { "name", "火山翻译 (字节跳动)" }, { "badge", "AK/SK · 200万/月" }, { "iconText", "火" }, { "iconClass", "volc" },
                    { "description", "字节跳动火山引擎机器翻译，每月 200 万字符免费额度，译文质量口碑极高" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("字节跳动出品，每月 200 万字符免费额度，译文质量口碑极高",
                        new object[] {
                            GuideLink("1. 开通机器翻译", "https://console.volcengine.com/translate"),
                            GuideLink("2. 获取 API 密钥", "https://console.volcengine.com/iam/keymanage/")
                        },
                        new[] {
                            "注册并登录火山引擎，完成个人实名认证",
                            "点上方「1. 开通机器翻译」，进入服务页点击「立即开通」",
                            "点上方「2. 获取 API 密钥」（或新建拥有 TranslateFullAccess 权限的子用户），新建并复制 Access Key ID 与 Secret Access Key",
                            "填入下方输入框，点「测试」通过后「保存启用」"
                        },
                        "Secret Access Key 创建后请及时妥善保存。") },
                    { "fields", new object[] {
                        Field("accessKeyId", "Access Key ID", "text", "在火山引擎密钥管理获取"),
                        Field("secretAccessKey", "Secret Access Key", "password", "填写你的 Secret Access Key")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "aliyun" }, { "name", "阿里云机器翻译" }, { "badge", "AK/SK · 100万/月" }, { "iconText", "阿" }, { "iconClass", "aliyun" },
                    { "description", "阿里云机器翻译通用版，每月 100 万字符免费额度，电商与技术文档表现出色" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("每月 100 万字符免费额度，电商与技术文档表现出色",
                        new object[] {
                            GuideLink("1. 开通机器翻译", "https://mt.console.aliyun.com/basic"),
                            GuideLink("2. 获取 AccessKey", "https://ram.console.aliyun.com/manage/ak")
                        },
                        new[] {
                            "登录阿里云并完成实名认证",
                            "点上方「1. 开通机器翻译」，免费开通「机器翻译通用版」",
                            "点上方「2. 获取 AccessKey」，创建并复制 AccessKey ID 与 AccessKey Secret（推荐用授予 AliyunMTFullAccess 的 RAM 子用户）",
                            "粘贴到下方输入框，点「测试」通过后「保存启用」"
                        },
                        "AccessKey Secret 仅在创建时显示一次，请注意保存。") },
                    { "fields", new object[] {
                        Field("accessKeyId", "AccessKey ID", "text", "在阿里云 RAM 控制台获取"),
                        Field("accessKeySecret", "AccessKey Secret", "password", "填写你的 AccessKey Secret")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "deepl" }, { "name", "DeepL 翻译" }, { "badge", "AppKey / DeepLX" }, { "iconText", "DL" }, { "iconClass", "deepl" },
                    { "description", "填写 DeepL 官方 API Key（支持免费版 :fx 与 Pro 版），或填写自建 DeepLX 接口地址" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("欧美语系译文质量标杆，Free 版每月 50 万字符免费，也支持自建 DeepLX",
                        new object[] { GuideLink("前往 DeepL 获取 Auth Key", "https://www.deepl.com/your-account/keys") },
                        new[] {
                            "点击上方按钮登录 DeepL 账号并订阅「DeepL API Free」（需绑定验证卡，免费额度内不扣费）",
                            "在「API Keys & Limits」页面复制以 :fx 结尾的 Auth Key",
                            "粘贴到下方 Auth Key 输入框（自定义 DeepLX 地址留空即走官方）",
                            "如直连超时可在插件页顶部配置代理，点「测试」通过后「保存启用」"
                        },
                        "如果你有自建或第三方 DeepLX 接口，直接填「自定义 DeepLX 地址」即可免官方 Key。") },
                    { "fields", new object[] {
                        Field("apiKey", "DeepL Auth Key", "password", "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx:fx"),
                        Field("customUrl", "自定义 DeepLX 地址（可选，留空走官方）", "text", "例如 http://127.0.0.1:1188/translate")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "baidu" }, { "name", "百度翻译 API" }, { "badge", "AppID + 密钥" }, { "iconText", "百" }, { "iconClass", "baidu" },
                    { "description", "填写百度翻译开放平台 APP ID 与密钥（每月免费 100 万字符，国内极速稳定）" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("实名认证后每月 100 万字符免费额度（标准版），国内极速稳定",
                        new object[] { GuideLink("前往百度翻译开放平台", "https://api.fanyi.baidu.com/") },
                        new[] {
                            "点击上方按钮注册/登录百度翻译开放平台并完成开发者认证",
                            "点击「立即使用」开通「通用文本翻译 API」",
                            "进入「管理控制台」→「开发者信息」，复制 APP ID 和密钥",
                            "填入下方两个输入框，点「测试」通过后「保存启用」"
                        },
                        "完成个人认证（免费）后，免费额度可从每月 5 万提升至 100 万字符。") },
                    { "fields", new object[] {
                        Field("appId", "APP ID", "text", "在 fanyi-api.baidu.com 获取"),
                        Field("appKey", "密钥 (Secret Key)", "password", "填写你的百度翻译密钥")
                    }}
                },
                new Dictionary<string, object> {
                    { "id", "youdao" }, { "name", "有道智云翻译" }, { "badge", "appKey + 密钥" }, { "iconText", "有" }, { "iconClass", "youdao" },
                    { "description", "填写有道智云开放平台应用 ID (appKey) 与应用密钥，专业中英长句与词典翻译" },
                    { "requiresKey", true }, { "wordOnly", false },
                    { "guide", Guide("网易有道官方 API，专业中英长句与词典翻译，新用户有体验金",
                        new object[] { GuideLink("前往有道智云控制台", "https://ai.youdao.com/console.s") },
                        new[] {
                            "点击上方按钮注册/登录有道智云 AI 开放平台",
                            "在「业务指南 / 自然语言翻译」下开通「文本翻译」服务",
                            "在「应用管理 → 我的应用」创建应用（接入方式选 API）并绑定文本翻译服务",
                            "复制应用详情里的「应用 ID (appKey)」与「应用密钥」，填入下方测试并保存"
                        },
                        "记得把新创建的应用和「文本翻译」实例绑定，否则会报 108/110 错误码。") },
                    { "fields", new object[] {
                        Field("appKey", "应用 ID (appKey)", "text", "在 ai.youdao.com 获取"),
                        Field("appSecret", "应用密钥 (appSecret)", "password", "填写你的有道智云应用密钥")
                    }}
                }
            };

            if (pluginOrder != null && pluginOrder.Count > 0)
            {
                var rank = new Dictionary<string, int>();
                for (int i = 0; i < pluginOrder.Count; i++)
                {
                    if (!rank.ContainsKey(pluginOrder[i])) rank[pluginOrder[i]] = i;
                }
                list.Sort((a, b) =>
                {
                    string ia = JsonUtil.GetStr(a, "id");
                    string ib = JsonUtil.GetStr(b, "id");
                    int ra = rank.ContainsKey(ia) ? rank[ia] : 9999;
                    int rb = rank.ContainsKey(ib) ? rank[ib] : 9999;
                    return ra.CompareTo(rb);
                });
            }
            return list;
        }

        public static bool IsSingleEnglishWord(string text)
        {
            return _wordRegex.IsMatch((text ?? "").Trim());
        }

        public static Dictionary<string, object> Translate(
            string pluginId,
            string text,
            string from,
            string to,
            string tone,
            Dictionary<string, object> pluginConfig,
            string proxyUrl,
            Action<string, string> onChunk = null,
            Func<bool> isCancelled = null)
        {
            switch (pluginId)
            {
                case "dict_free": return TranslateDictFree(text, proxyUrl);
                case "ai_llm": return TranslateAiLlm(text, from, to, tone, pluginConfig, proxyUrl, onChunk, isCancelled);
                case "bing_free": return TranslateBingFree(text, from, to, proxyUrl);
                case "google_free": return TranslateGoogleFree(text, from, to, pluginConfig, proxyUrl);
                case "niutrans": return TranslateNiutrans(text, from, to, pluginConfig, proxyUrl);
                case "caiyun": return TranslateCaiyun(text, from, to, pluginConfig, proxyUrl);
                case "tencent": return TranslateTencent(text, from, to, pluginConfig, proxyUrl);
                case "volcengine": return TranslateVolcengine(text, from, to, pluginConfig, proxyUrl);
                case "aliyun": return TranslateAliyun(text, from, to, pluginConfig, proxyUrl);
                case "deepl": return TranslateDeepl(text, from, to, pluginConfig, proxyUrl);
                case "baidu": return TranslateBaidu(text, from, to, pluginConfig, proxyUrl);
                case "youdao": return TranslateYoudao(text, from, to, pluginConfig, proxyUrl);
                default: throw new Exception("未知插件: " + pluginId);
            }
        }

        static string MapLang(Dictionary<string, string> map, string key, string defVal)
        {
            if (key != null && map.ContainsKey(key)) return map[key];
            return defVal;
        }

        static Dictionary<string, object> TranslateDictFree(string text, string proxyUrl)
        {
            string word = (text ?? "").Trim();
            if (!IsSingleEnglishWord(word)) return new Dictionary<string, object> { { "skipped", true } };

            var sw = Stopwatch.StartNew();
            string url = "https://dict.youdao.com/jsonapi?q=" + Uri.EscapeDataString(word) + "&le=en";
            var res = HttpHelper.Request(url, "GET", null, null, 10000, proxyUrl);
            if (res.Status != 200) throw new Exception("有道词典 HTTP " + res.Status);
            var data = JsonUtil.DeserializeDict(res.Text);
            var ec = JsonUtil.GetDict(data, "ec");
            var wordArr = ec.ContainsKey("word") ? ec["word"] as object[] : null;
            if (wordArr == null || wordArr.Length == 0) return new Dictionary<string, object> { { "skipped", true } };
            var ecWord = wordArr[0] as Dictionary<string, object>;
            if (ecWord == null) return new Dictionary<string, object> { { "skipped", true } };

            var meanings = new List<Dictionary<string, object>>();
            var trs = ecWord.ContainsKey("trs") ? ecWord["trs"] as object[] : null;
            if (trs != null)
            {
                for (int i = 0; i < Math.Min(6, trs.Length); i++)
                {
                    try
                    {
                        var trObj = trs[i] as Dictionary<string, object>;
                        var trArr = trObj["tr"] as object[];
                        var lObj = (trArr[0] as Dictionary<string, object>)["l"] as Dictionary<string, object>;
                        var iArr = lObj["i"] as object[];
                        string rawLine = Convert.ToString(iArr[0]);
                        if (string.IsNullOrEmpty(rawLine)) continue;
                        var m = _posRegex.Match(rawLine);
                        meanings.Add(m.Success
                            ? new Dictionary<string, object> { { "pos", m.Groups[1].Value }, { "def", m.Groups[2].Value } }
                            : new Dictionary<string, object> { { "pos", "释义" }, { "def", rawLine } });
                    }
                    catch { }
                }
            }

            string exampleEn = "", exampleZh = "";
            try
            {
                var blng = JsonUtil.GetDict(data, "blng_sents_part");
                var pairs = blng.ContainsKey("sentence-pair") ? blng["sentence-pair"] as object[] : null;
                if (pairs != null && pairs.Length > 0)
                {
                    var p0 = pairs[0] as Dictionary<string, object>;
                    exampleEn = _htmlTagRegex.Replace(JsonUtil.GetStr(p0, "sentence"), "");
                    exampleZh = _htmlTagRegex.Replace(JsonUtil.GetStr(p0, "sentence-translation"), "");
                }
            }
            catch { }

            var synonyms = new List<string>();
            try
            {
                var syno = JsonUtil.GetDict(data, "syno");
                var synos = syno.ContainsKey("synos") ? syno["synos"] as object[] : null;
                if (synos != null)
                {
                    foreach (var gObj in synos)
                    {
                        var g = JsonUtil.GetDict(gObj as Dictionary<string, object>, "syno");
                        var ws = g.ContainsKey("ws") ? g["ws"] as object[] : null;
                        if (ws == null) continue;
                        foreach (var wObj in ws)
                        {
                            string w = JsonUtil.GetStr(wObj as Dictionary<string, object>, "w");
                            if (!string.IsNullOrEmpty(w) && synonyms.Count < 6 && !synonyms.Contains(w)) synonyms.Add(w);
                        }
                    }
                }
            }
            catch { }

            string usPhone = JsonUtil.GetStr(ecWord, "usphone");
            string ukPhone = JsonUtil.GetStr(ecWord, "ukphone");
            var dict = new Dictionary<string, object>
            {
                { "word", word },
                { "us", string.IsNullOrEmpty(usPhone) ? "" : "/" + usPhone + "/" },
                { "uk", string.IsNullOrEmpty(ukPhone) ? "" : "/" + ukPhone + "/" },
                { "usAudio", "https://dict.youdao.com/dictvoice?audio=" + Uri.EscapeDataString(word) + "&type=2" },
                { "ukAudio", "https://dict.youdao.com/dictvoice?audio=" + Uri.EscapeDataString(word) + "&type=1" },
                { "meanings", meanings },
                { "exampleEn", exampleEn },
                { "exampleZh", exampleZh },
                { "synonyms", synonyms }
            };

            var summaryParts = new List<string>();
            foreach (var m in meanings) summaryParts.Add(JsonUtil.GetStr(m, "pos") + " " + JsonUtil.GetStr(m, "def"));
            sw.Stop();
            return new Dictionary<string, object>
            {
                { "text", string.Join("；", summaryParts.ToArray()) },
                { "dict", dict },
                { "detectedLang", "en" },
                { "latencyMs", (int)sw.ElapsedMilliseconds }
            };
        }

        static Dictionary<string, object> TranslateBingFree(string text, string from, string to, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string ig, key, token, cookie;
            lock (_bingLock)
            {
                long now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                if (string.IsNullOrEmpty(_bingToken) || now >= _bingExpireAt)
                {
                    var page = HttpHelper.Request("https://cn.bing.com/translator", "GET",
                        new Dictionary<string, string> { { "Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8" } }, null, 12000, proxyUrl);
                    if (page.Status != 200) throw new Exception("无法访问 Bing 翻译页面 (HTTP " + page.Status + ")");
                    var igM = Regex.Match(page.Text, @"IG:""([A-Za-z0-9]+)""");
                    var pM = Regex.Match(page.Text, @"params_AbusePreventionHelper\s*=\s*\[(\d+),""([^""]+)"",(\d+)\]");
                    if (!igM.Success || !pM.Success) throw new Exception("未能解析 Bing 翻译会话令牌");
                    _bingIg = igM.Groups[1].Value;
                    _bingKey = pM.Groups[1].Value;
                    _bingToken = pM.Groups[2].Value;
                    var cookies = new List<string>();
                    string[] rawCookies = page.Headers.GetValues("Set-Cookie");
                    if (rawCookies != null)
                    {
                        foreach (string c in rawCookies) cookies.Add(c.Split(';')[0]);
                    }
                    _bingCookie = string.Join("; ", cookies.ToArray());
                    long ttl = 900000;
                    long parsedTtl;
                    if (long.TryParse(pM.Groups[3].Value, out parsedTtl)) ttl = Math.Min(parsedTtl, 900000);
                    _bingExpireAt = now + ttl;
                }
                ig = _bingIg; key = _bingKey; token = _bingToken; cookie = _bingCookie;
            }

            var langMap = new Dictionary<string, string> {
                {"auto","auto-detect"},{"zh","zh-Hans"},{"zh-tw","zh-Hant"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"}
            };
            string body = HttpHelper.FormEncode(new Dictionary<string, string> {
                {"fromLang", MapLang(langMap, from, "auto-detect")},
                {"text", text},
                {"to", MapLang(langMap, to, "zh-Hans")},
                {"token", token},
                {"key", key},
                {"tryFetchingGenderDebiasedTranslations", "true"}
            });
            var hdrs = new Dictionary<string, string> {
                {"Content-Type", "application/x-www-form-urlencoded"},
                {"Origin", "https://cn.bing.com"},
                {"Referer", "https://cn.bing.com/translator"}
            };
            if (!string.IsNullOrEmpty(cookie)) hdrs["Cookie"] = cookie;

            var res = HttpHelper.Request("https://cn.bing.com/ttranslatev3?isVertical=1&&IG=" + ig + "&IID=translator.5028", "POST", hdrs, body, 12000, proxyUrl);
            if (res.Status != 200) { lock (_bingLock) { _bingToken = ""; } throw new Exception("微软 Bing 翻译失败 (HTTP " + res.Status + ")"); }

            var arr = JsonUtil.Deserialize(res.Text) as object[];
            if (arr == null || arr.Length == 0) { lock (_bingLock) { _bingToken = ""; } throw new Exception("Bing 返回格式异常"); }
            var item = arr[0] as Dictionary<string, object>;
            var trans = item != null && item.ContainsKey("translations") ? item["translations"] as object[] : null;
            string outText = (trans != null && trans.Length > 0) ? JsonUtil.GetStr(trans[0] as Dictionary<string, object>, "text") : "";
            string det = JsonUtil.GetStr(JsonUtil.GetDict(item, "detectedLanguage"), "language");
            sw.Stop();
            return new Dictionary<string, object> { { "text", outText }, { "detectedLang", det }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static Dictionary<string, object> TranslateGoogleFree(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string host = JsonUtil.GetStr(cfg, "mirrorHost", "translate.googleapis.com").Trim();
            if (string.IsNullOrEmpty(host)) host = "translate.googleapis.com";
            host = Regex.Replace(host, @"^https?://", "").TrimEnd('/');

            var langMap = new Dictionary<string, string> {
                {"auto","auto"},{"zh","zh-CN"},{"zh-tw","zh-TW"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"}
            };
            string sl = MapLang(langMap, from, "auto");
            string tl = MapLang(langMap, to, "zh-CN");
            Exception lastErr = null;

            foreach (string client in new[] { "at", "gtx" })
            {
                try
                {
                    string qs = HttpHelper.FormEncode(new Dictionary<string, string> { { "client", client }, { "sl", sl }, { "tl", tl }, { "dt", "t" }, { "q", text } });
                    var res = HttpHelper.Request("https://" + host + "/translate_a/single?" + qs, "GET", null, null, 10000, proxyUrl);
                    if (res.Status != 200) { lastErr = new Exception("Google 翻译请求失败 (HTTP " + res.Status + ")"); continue; }
                    var data = JsonUtil.Deserialize(res.Text) as object[];
                    var sb = new StringBuilder();
                    var segs = (data != null && data.Length > 0) ? data[0] as object[] : null;
                    if (segs != null)
                    {
                        foreach (var sObj in segs)
                        {
                            var seg = sObj as object[];
                            if (seg != null && seg.Length > 0 && seg[0] != null) sb.Append(Convert.ToString(seg[0]));
                        }
                    }
                    string det = (data != null && data.Length > 2 && data[2] != null) ? Convert.ToString(data[2]) : "";
                    sw.Stop();
                    return new Dictionary<string, object> { { "text", sb.ToString() }, { "detectedLang", det }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
                }
                catch (Exception ex) { lastErr = ex; }
            }
            throw lastErr ?? new Exception("Google 翻译暂时不可用，请检查代理设置");
        }

        static Dictionary<string, object> TranslateNiutrans(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string apiKey = JsonUtil.GetStr(cfg, "apiKey").Trim();
            if (string.IsNullOrEmpty(apiKey)) throw new Exception("请先在「插件」中填写小牛翻译 API Key");

            var langMap = new Dictionary<string, string> {
                {"auto","auto"},{"zh","zh"},{"zh-tw","cht"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"}
            };
            string body = JsonUtil.Serialize(new Dictionary<string, object> {
                {"from", MapLang(langMap, from, "auto")},
                {"to", MapLang(langMap, to, "zh")},
                {"apikey", apiKey},
                {"src_text", text}
            });
            var res = HttpHelper.Request("https://api.niutrans.com/NiuTransServer/translation", "POST",
                new Dictionary<string, string> { { "Content-Type", "application/json" } }, body, 12000, proxyUrl);
            var data = JsonUtil.DeserializeDict(res.Text);
            string errCode = JsonUtil.GetStr(data, "error_code");
            if (!string.IsNullOrEmpty(errCode)) throw new Exception("小牛翻译错误 (" + errCode + "): " + JsonUtil.GetStr(data, "error_msg", "请检查 API Key"));
            sw.Stop();
            return new Dictionary<string, object> {
                { "text", JsonUtil.GetStr(data, "tgt_text").Trim() },
                { "detectedLang", JsonUtil.GetStr(data, "from") },
                { "latencyMs", (int)sw.ElapsedMilliseconds }
            };
        }

        static Dictionary<string, object> TranslateAiLlm(string text, string from, string to, string tone, Dictionary<string, object> cfg, string proxyUrl, Action<string, string> onChunk, Func<bool> isCancelled)
        {
            var sw = Stopwatch.StartNew();
            string baseUrl = JsonUtil.GetStr(cfg, "baseUrl", "https://api.deepseek.com/v1").Trim().TrimEnd('/');
            string apiKey = JsonUtil.GetStr(cfg, "apiKey").Trim();
            string model = JsonUtil.GetStr(cfg, "model", "deepseek-chat").Trim();
            bool isLocal = Regex.IsMatch(baseUrl, @"^https?://(127\.0\.0\.1|localhost)", RegexOptions.IgnoreCase);
            if (string.IsNullOrEmpty(apiKey) && !isLocal) throw new Exception("请先在「插件」中填写 AI 模型的 API Key");

            var langNames = new Dictionary<string, string> {
                {"auto","自动识别原语言"},{"zh","简体中文"},{"zh-tw","繁体中文"},{"en","英语 (English)"},{"ja","日语"},{"ko","韩语"},{"fr","法语"},{"de","德语"},{"es","西班牙语"},{"ru","俄语"}
            };
            string toneGuide = tone == "academic"
                ? "译文采用严谨、书面化的学术论文与专业文档风格，术语精准。"
                : (tone == "casual" ? "译文采用轻松、地道、贴近日常对话的口语化风格。" : "译文自然地道、忠实原意、符合目标语言的母语表达习惯。");

            string sysPrompt = "你是一位顶级专业翻译与语言顾问。\n任务：将用户输入从「" + MapLang(langNames, from, "自动识别原语言") + "」翻译为「" + MapLang(langNames, to, "简体中文") + "」。\n风格要求：" + toneGuide + "\n输出格式严格遵守：直接输出译文本身；如果原文包含关键术语、典故、习语或容易误解的语法点，另起一行输出 `---NOTE---` 后用 1~2 句简明中文给出语境小贴士；若无需解释则不要输出 `---NOTE---`。不要输出任何多余客套话。";

            string endpoint = baseUrl.EndsWith("/chat/completions") ? baseUrl : baseUrl + "/chat/completions";
            var hdrs = new Dictionary<string, string> { { "Content-Type", "application/json" } };
            if (!string.IsNullOrEmpty(apiKey)) hdrs["Authorization"] = "Bearer " + apiKey;

            bool useStream = onChunk != null;
            string payload = JsonUtil.Serialize(new Dictionary<string, object> {
                {"model", model}, {"temperature", 0.25}, {"stream", useStream},
                {"messages", new object[] {
                    new Dictionary<string, object> { {"role","system"}, {"content", sysPrompt} },
                    new Dictionary<string, object> { {"role","user"}, {"content", text} }
                }}
            });

            var full = new StringBuilder();
            var res = HttpHelper.Request(endpoint, "POST", hdrs, payload, 45000, proxyUrl, useStream ? (Action<string>)(line =>
            {
                string trimmed = line.Trim();
                if (!trimmed.StartsWith("data:")) return;
                string dataStr = trimmed.Substring(5).Trim();
                if (dataStr == "[DONE]" || string.IsNullOrEmpty(dataStr)) return;
                try
                {
                    var parsed = JsonUtil.DeserializeDict(dataStr);
                    var choices = parsed.ContainsKey("choices") ? parsed["choices"] as object[] : null;
                    if (choices != null && choices.Length > 0)
                    {
                        var delta = JsonUtil.GetDict(choices[0] as Dictionary<string, object>, "delta");
                        string content = JsonUtil.GetStr(delta, "content");
                        if (!string.IsNullOrEmpty(content))
                        {
                            full.Append(content);
                            onChunk(content, full.ToString());
                        }
                    }
                }
                catch { }
            }) : null, isCancelled);

            if (res.Status != 200) throw new Exception("AI 接口错误 (HTTP " + res.Status + "): " + (res.Text.Length > 140 ? res.Text.Substring(0, 140) : res.Text));

            string contentStr = full.ToString();
            if (!useStream)
            {
                var parsed = JsonUtil.DeserializeDict(res.Text);
                var choices = parsed.ContainsKey("choices") ? parsed["choices"] as object[] : null;
                if (choices != null && choices.Length > 0)
                {
                    contentStr = JsonUtil.GetStr(JsonUtil.GetDict(choices[0] as Dictionary<string, object>, "message"), "content");
                }
            }

            string mainText = contentStr, notePart = "";
            int sep = contentStr.IndexOf("---NOTE---", StringComparison.Ordinal);
            if (sep >= 0) { mainText = contentStr.Substring(0, sep); notePart = contentStr.Substring(sep + 10); }
            sw.Stop();
            return new Dictionary<string, object> { { "text", mainText.Trim() }, { "note", notePart.Trim() }, { "model", model }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        public static Dictionary<string, object> RunAiVisionOcr(string dataUrl, Dictionary<string, object> aiCfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string baseUrl = JsonUtil.GetStr(aiCfg, "baseUrl").Trim().TrimEnd('/');
            string apiKey = JsonUtil.GetStr(aiCfg, "apiKey").Trim();
            string visionModel = JsonUtil.GetStr(aiCfg, "visionModel", JsonUtil.GetStr(aiCfg, "model", "gpt-4o-mini")).Trim();
            bool isLocal = Regex.IsMatch(baseUrl, @"^https?://(127\.0\.0\.1|localhost)", RegexOptions.IgnoreCase);
            if (string.IsNullOrEmpty(baseUrl) || (string.IsNullOrEmpty(apiKey) && !isLocal))
                throw new Exception("使用 AI 视觉 OCR 需先在「插件 → AI 语境翻译」中填写 API Key");
            if (!dataUrl.StartsWith("data:")) dataUrl = "data:image/png;base64," + dataUrl;

            string endpoint = baseUrl.EndsWith("/chat/completions") ? baseUrl : baseUrl + "/chat/completions";
            var hdrs = new Dictionary<string, string> { { "Content-Type", "application/json" } };
            if (!string.IsNullOrEmpty(apiKey)) hdrs["Authorization"] = "Bearer " + apiKey;

            string payload = JsonUtil.Serialize(new Dictionary<string, object> {
                {"model", visionModel}, {"temperature", 0.1},
                {"messages", new object[] {
                    new Dictionary<string, object> {
                        {"role", "user"},
                        {"content", new object[] {
                            new Dictionary<string, object> { {"type","text"}, {"text","请精确识别并提取这张图片中的所有文字内容。保持原有段落和代码/公式结构，不要添加任何额外说明、前缀或翻译，只输出识别到的原文。"} },
                            new Dictionary<string, object> { {"type","image_url"}, {"image_url", new Dictionary<string, object> { {"url", dataUrl} } } }
                        }}
                    }
                }}
            });

            var res = HttpHelper.Request(endpoint, "POST", hdrs, payload, 45000, proxyUrl);
            if (res.Status != 200) throw new Exception("AI 视觉 OCR 失败 (HTTP " + res.Status + ")");
            var data = JsonUtil.DeserializeDict(res.Text);
            var choices = data.ContainsKey("choices") ? data["choices"] as object[] : null;
            string outText = (choices != null && choices.Length > 0) ? JsonUtil.GetStr(JsonUtil.GetDict(choices[0] as Dictionary<string, object>, "message"), "content").Trim() : "";
            sw.Stop();
            return new Dictionary<string, object> {
                { "ok", true }, { "mode", "ai" }, { "engine", "AI 视觉 OCR (" + visionModel + ")" }, { "text", outText }, { "latencyMs", (int)sw.ElapsedMilliseconds }
            };
        }

        static Dictionary<string, object> TranslateCaiyun(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string token = JsonUtil.GetStr(cfg, "token").Trim();
            if (string.IsNullOrEmpty(token)) throw new Exception("请先填写彩云小译 Token");
            var langMap = new Dictionary<string, string> { {"auto","auto"},{"zh","zh"},{"zh-tw","zh"},{"en","en"},{"ja","ja"} };
            if (!langMap.ContainsKey(to)) throw new Exception("彩云小译目前仅支持中、英、日互译");
            string src = MapLang(langMap, from, "auto");
            string body = JsonUtil.Serialize(new Dictionary<string, object> {
                {"source", text.Split('\n')}, {"trans_type", src + "2" + langMap[to]},
                {"request_id", "poptrans_" + DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}, {"detect", src == "auto"}
            });
            var res = HttpHelper.Request("https://api.interpreter.caiyunai.com/v1/translator", "POST",
                new Dictionary<string, string> { { "Content-Type", "application/json" }, { "x-authorization", "token " + token } }, body, 12000, proxyUrl);
            if (res.Status != 200) throw new Exception("彩云小译失败 (HTTP " + res.Status + ")");
            var data = JsonUtil.DeserializeDict(res.Text);
            var tgt = data.ContainsKey("target") ? data["target"] as object[] : null;
            string outText = tgt != null ? string.Join("\n", Array.ConvertAll(tgt, x => Convert.ToString(x))) : JsonUtil.GetStr(data, "target");
            sw.Stop();
            return new Dictionary<string, object> { { "text", outText.Trim() }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static byte[] HmacSha256(byte[] key, string msg)
        {
            using (var h = new HMACSHA256(key)) return h.ComputeHash(Encoding.UTF8.GetBytes(msg));
        }

        static string ToHex(byte[] bytes)
        {
            var sb = new StringBuilder(bytes.Length * 2);
            foreach (byte b in bytes) sb.Append(b.ToString("x2"));
            return sb.ToString();
        }

        static string Sha256Hex(string msg)
        {
            using (var sha = SHA256.Create()) return ToHex(sha.ComputeHash(Encoding.UTF8.GetBytes(msg)));
        }

        static string Md5Hex(string msg)
        {
            using (var md5 = MD5.Create()) return ToHex(md5.ComputeHash(Encoding.UTF8.GetBytes(msg)));
        }

        static Dictionary<string, object> TranslateTencent(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string sid = JsonUtil.GetStr(cfg, "secretId").Trim();
            string sk = JsonUtil.GetStr(cfg, "secretKey").Trim();
            string region = JsonUtil.GetStr(cfg, "region", "ap-beijing").Trim();
            if (string.IsNullOrEmpty(sid) || string.IsNullOrEmpty(sk)) throw new Exception("请先填写腾讯翻译君 SecretId 和 SecretKey");

            var langMap = new Dictionary<string, string> { {"auto","auto"},{"zh","zh"},{"zh-tw","zh-TW"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"} };
            string host = "tmt.tencentcloudapi.com", service = "tmt", action = "TextTranslate", version = "2018-03-21";
            long ts = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            string date = DateTimeOffset.FromUnixTimeSeconds(ts).UtcDateTime.ToString("yyyy-MM-dd");
            string payload = JsonUtil.Serialize(new Dictionary<string, object> {
                {"SourceText", text}, {"Source", MapLang(langMap, from, "auto")}, {"Target", MapLang(langMap, to, "zh")}, {"ProjectId", 0}
            });
            string canonicalHeaders = "content-type:application/json; charset=utf-8\nhost:" + host + "\nx-tc-action:" + action.ToLowerInvariant() + "\n";
            string signedHeaders = "content-type;host;x-tc-action";
            string canonicalReq = "POST\n/\n\n" + canonicalHeaders + "\n" + signedHeaders + "\n" + Sha256Hex(payload);
            string scope = date + "/" + service + "/tc3_request";
            string strToSign = "TC3-HMAC-SHA256\n" + ts + "\n" + scope + "\n" + Sha256Hex(canonicalReq);
            byte[] sDate = HmacSha256(Encoding.UTF8.GetBytes("TC3" + sk), date);
            byte[] sService = HmacSha256(sDate, service);
            byte[] sSigning = HmacSha256(sService, "tc3_request");
            string sig = ToHex(HmacSha256(sSigning, strToSign));
            string auth = "TC3-HMAC-SHA256 Credential=" + sid + "/" + scope + ", SignedHeaders=" + signedHeaders + ", Signature=" + sig;

            var res = HttpHelper.Request("https://" + host + "/", "POST", new Dictionary<string, string> {
                {"Authorization", auth}, {"Content-Type", "application/json; charset=utf-8"}, {"Host", host},
                {"X-TC-Action", action}, {"X-TC-Timestamp", ts.ToString()}, {"X-TC-Version", version}, {"X-TC-Region", region}
            }, payload, 12000, proxyUrl);
            var resp = JsonUtil.GetDict(JsonUtil.DeserializeDict(res.Text), "Response");
            var err = JsonUtil.GetDict(resp, "Error");
            if (err.Count > 0) throw new Exception("腾讯翻译错误: " + JsonUtil.GetStr(err, "Message"));
            sw.Stop();
            return new Dictionary<string, object> { { "text", JsonUtil.GetStr(resp, "TargetText") }, { "detectedLang", JsonUtil.GetStr(resp, "Source") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static Dictionary<string, object> TranslateVolcengine(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string ak = JsonUtil.GetStr(cfg, "accessKeyId").Trim();
            string sk = JsonUtil.GetStr(cfg, "secretAccessKey").Trim();
            if (string.IsNullOrEmpty(ak) || string.IsNullOrEmpty(sk)) throw new Exception("请先填写火山翻译 Access Key ID 和 Secret Access Key");

            var langMap = new Dictionary<string, string> { {"auto",""},{"zh","zh"},{"zh-tw","zh-Hant"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"} };
            string host = "translate.volcengineapi.com", service = "translate", region = "cn-north-1", query = "Action=TranslateText&Version=2020-06-01";
            var bodyObj = new Dictionary<string, object> { { "TargetLanguage", MapLang(langMap, to, "zh") }, { "TextList", new[] { text } } };
            string srcL = MapLang(langMap, from, "");
            if (!string.IsNullOrEmpty(srcL)) bodyObj["SourceLanguage"] = srcL;
            string payload = JsonUtil.Serialize(bodyObj);

            string xDate = DateTime.UtcNow.ToString("yyyyMMdd'T'HHmmss'Z'");
            string shortDate = xDate.Substring(0, 8);
            string bodyHash = Sha256Hex(payload);
            string signedHeaders = "content-type;host;x-content-sha256;x-date";
            string canonicalHeaders = "content-type:application/json\nhost:" + host + "\nx-content-sha256:" + bodyHash + "\nx-date:" + xDate + "\n";
            string canonicalReq = "POST\n/\n" + query + "\n" + canonicalHeaders + "\n" + signedHeaders + "\n" + bodyHash;
            string scope = shortDate + "/" + region + "/" + service + "/request";
            string strToSign = "HMAC-SHA256\n" + xDate + "\n" + scope + "\n" + Sha256Hex(canonicalReq);
            byte[] kDate = HmacSha256(Encoding.UTF8.GetBytes(sk), shortDate);
            byte[] kReg = HmacSha256(kDate, region);
            byte[] kSvc = HmacSha256(kReg, service);
            byte[] kSign = HmacSha256(kSvc, "request");
            string sig = ToHex(HmacSha256(kSign, strToSign));
            string auth = "HMAC-SHA256 Credential=" + ak + "/" + scope + ", SignedHeaders=" + signedHeaders + ", Signature=" + sig;

            var res = HttpHelper.Request("https://" + host + "/?" + query, "POST", new Dictionary<string, string> {
                {"Content-Type", "application/json"}, {"Host", host}, {"X-Date", xDate}, {"X-Content-Sha256", bodyHash}, {"Authorization", auth}
            }, payload, 12000, proxyUrl);
            var data = JsonUtil.DeserializeDict(res.Text);
            var metaErr = JsonUtil.GetDict(JsonUtil.GetDict(data, "ResponseMetadata"), "Error");
            if (metaErr.Count > 0) throw new Exception("火山翻译错误: " + JsonUtil.GetStr(metaErr, "Message"));
            var list = data.ContainsKey("TranslationList") ? data["TranslationList"] as object[] : null;
            var first = (list != null && list.Length > 0) ? list[0] as Dictionary<string, object> : null;
            sw.Stop();
            return new Dictionary<string, object> { { "text", JsonUtil.GetStr(first, "Translation") }, { "detectedLang", JsonUtil.GetStr(first, "DetectedSourceLanguage") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static string PercentEncode(string s)
        {
            return Uri.EscapeDataString(s ?? "")
                .Replace("!", "%21").Replace("'", "%27").Replace("(", "%28").Replace(")", "%29").Replace("*", "%2A");
        }

        static Dictionary<string, object> TranslateAliyun(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string ak = JsonUtil.GetStr(cfg, "accessKeyId").Trim();
            string sk = JsonUtil.GetStr(cfg, "accessKeySecret").Trim();
            if (string.IsNullOrEmpty(ak) || string.IsNullOrEmpty(sk)) throw new Exception("请先填写阿里云 AccessKey ID 和 AccessKey Secret");

            var langMap = new Dictionary<string, string> { {"auto","auto"},{"zh","zh"},{"zh-tw","zh-tw"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"} };
            var p = new SortedDictionary<string, string>(StringComparer.Ordinal) {
                {"AccessKeyId", ak}, {"Action", "TranslateGeneral"}, {"Format", "JSON"}, {"FormatType", "text"},
                {"Scene", "general"}, {"SignatureMethod", "HMAC-SHA1"}, {"SignatureNonce", Guid.NewGuid().ToString("N")},
                {"SignatureVersion", "1.0"}, {"SourceLanguage", MapLang(langMap, from, "auto")}, {"SourceText", text},
                {"TargetLanguage", MapLang(langMap, to, "zh")}, {"Timestamp", DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")}, {"Version", "2018-10-12"}
            };
            var parts = new List<string>();
            foreach (var kv in p) parts.Add(PercentEncode(kv.Key) + "=" + PercentEncode(kv.Value));
            string canonical = string.Join("&", parts.ToArray());
            string strToSign = "POST&" + PercentEncode("/") + "&" + PercentEncode(canonical);
            string sig;
            using (var h = new HMACSHA1(Encoding.UTF8.GetBytes(sk + "&"))) sig = Convert.ToBase64String(h.ComputeHash(Encoding.UTF8.GetBytes(strToSign)));
            string body = canonical + "&Signature=" + PercentEncode(sig);

            var res = HttpHelper.Request("https://mt.cn-hangzhou.aliyuncs.com/", "POST",
                new Dictionary<string, string> { { "Content-Type", "application/x-www-form-urlencoded" } }, body, 12000, proxyUrl);
            var data = JsonUtil.DeserializeDict(res.Text);
            string code = JsonUtil.GetStr(data, "Code");
            if (!string.IsNullOrEmpty(code) && code != "200") throw new Exception("阿里云翻译错误 (" + code + "): " + JsonUtil.GetStr(data, "Message"));
            var d = JsonUtil.GetDict(data, "Data");
            sw.Stop();
            return new Dictionary<string, object> { { "text", JsonUtil.GetStr(d, "Translated") }, { "detectedLang", JsonUtil.GetStr(d, "DetectedLanguage") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static Dictionary<string, object> TranslateDeepl(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string apiKey = JsonUtil.GetStr(cfg, "apiKey").Trim();
            string customUrl = JsonUtil.GetStr(cfg, "customUrl").Trim();
            var langMap = new Dictionary<string, string> { {"auto",""},{"zh","ZH"},{"zh-tw","ZH-HANT"},{"en","EN"},{"ja","JA"},{"ko","KO"},{"fr","FR"},{"de","DE"},{"es","ES"},{"ru","RU"} };
            string target = MapLang(langMap, to, "ZH");
            string source = MapLang(langMap, from, "");

            if (!string.IsNullOrEmpty(customUrl))
            {
                var hdrs = new Dictionary<string, string> { { "Content-Type", "application/json" } };
                if (!string.IsNullOrEmpty(apiKey)) hdrs["Authorization"] = "Bearer " + apiKey;
                string body = JsonUtil.Serialize(new Dictionary<string, object> { { "text", text }, { "source_lang", string.IsNullOrEmpty(source) ? "auto" : source }, { "target_lang", target } });
                var res = HttpHelper.Request(customUrl, "POST", hdrs, body, 15000, proxyUrl);
                if (res.Status != 200) throw new Exception("DeepLX 请求失败 (HTTP " + res.Status + ")");
                var data = JsonUtil.DeserializeDict(res.Text);
                sw.Stop();
                return new Dictionary<string, object> { { "text", JsonUtil.GetStr(data, "data") }, { "detectedLang", JsonUtil.GetStr(data, "source_lang") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
            }

            if (string.IsNullOrEmpty(apiKey)) throw new Exception("请先填写 DeepL Auth Key 或 DeepLX 地址");
            string url = apiKey.EndsWith(":fx") ? "https://api-free.deepl.com/v2/translate" : "https://api.deepl.com/v2/translate";
            var b = new Dictionary<string, object> { { "text", new[] { text } }, { "target_lang", target } };
            if (!string.IsNullOrEmpty(source)) b["source_lang"] = source;
            var res2 = HttpHelper.Request(url, "POST", new Dictionary<string, string> { { "Authorization", "DeepL-Auth-Key " + apiKey }, { "Content-Type", "application/json" } }, JsonUtil.Serialize(b), 15000, proxyUrl);
            if (res2.Status != 200) throw new Exception("DeepL API 错误 (HTTP " + res2.Status + ")");
            var d2 = JsonUtil.DeserializeDict(res2.Text);
            var arr = d2.ContainsKey("translations") ? d2["translations"] as object[] : null;
            var first = (arr != null && arr.Length > 0) ? arr[0] as Dictionary<string, object> : null;
            sw.Stop();
            return new Dictionary<string, object> { { "text", JsonUtil.GetStr(first, "text") }, { "detectedLang", JsonUtil.GetStr(first, "detected_source_language") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static Dictionary<string, object> TranslateBaidu(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string appId = JsonUtil.GetStr(cfg, "appId").Trim();
            string appKey = JsonUtil.GetStr(cfg, "appKey").Trim();
            if (string.IsNullOrEmpty(appId) || string.IsNullOrEmpty(appKey)) throw new Exception("请先填写百度翻译 APP ID 和密钥");

            var langMap = new Dictionary<string, string> { {"auto","auto"},{"zh","zh"},{"zh-tw","cht"},{"en","en"},{"ja","jp"},{"ko","kor"},{"fr","fra"},{"de","de"},{"es","spa"},{"ru","ru"} };
            string salt = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds().ToString();
            string sign = Md5Hex(appId + text + salt + appKey);
            string body = HttpHelper.FormEncode(new Dictionary<string, string> {
                {"q", text}, {"from", MapLang(langMap, from, "auto")}, {"to", MapLang(langMap, to, "zh")}, {"appid", appId}, {"salt", salt}, {"sign", sign}
            });
            var res = HttpHelper.Request("https://fanyi-api.baidu.com/api/trans/vip/translate", "POST",
                new Dictionary<string, string> { { "Content-Type", "application/x-www-form-urlencoded" } }, body, 12000, proxyUrl);
            var data = JsonUtil.DeserializeDict(res.Text);
            string errCode = JsonUtil.GetStr(data, "error_code");
            if (!string.IsNullOrEmpty(errCode)) throw new Exception("百度翻译错误 (" + errCode + "): " + JsonUtil.GetStr(data, "error_msg"));
            var arr = data.ContainsKey("trans_result") ? data["trans_result"] as object[] : null;
            var lines = new List<string>();
            if (arr != null) { foreach (var r in arr) lines.Add(JsonUtil.GetStr(r as Dictionary<string, object>, "dst")); }
            sw.Stop();
            return new Dictionary<string, object> { { "text", string.Join("\n", lines.ToArray()) }, { "detectedLang", JsonUtil.GetStr(data, "from") }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }

        static Dictionary<string, object> TranslateYoudao(string text, string from, string to, Dictionary<string, object> cfg, string proxyUrl)
        {
            var sw = Stopwatch.StartNew();
            string appKey = JsonUtil.GetStr(cfg, "appKey").Trim();
            string appSecret = JsonUtil.GetStr(cfg, "appSecret").Trim();
            if (string.IsNullOrEmpty(appKey) || string.IsNullOrEmpty(appSecret)) throw new Exception("请先填写有道智云 appKey 和应用密钥");

            var langMap = new Dictionary<string, string> { {"auto","auto"},{"zh","zh-CHS"},{"zh-tw","zh-CHT"},{"en","en"},{"ja","ja"},{"ko","ko"},{"fr","fr"},{"de","de"},{"es","es"},{"ru","ru"} };
            string salt = Guid.NewGuid().ToString("N");
            string curtime = DateTimeOffset.UtcNow.ToUnixTimeSeconds().ToString();
            string input = text.Length <= 20 ? text : (text.Substring(0, 10) + text.Length + text.Substring(text.Length - 10));
            string sign = Sha256Hex(appKey + input + salt + curtime + appSecret);
            string body = HttpHelper.FormEncode(new Dictionary<string, string> {
                {"q", text}, {"from", MapLang(langMap, from, "auto")}, {"to", MapLang(langMap, to, "zh-CHS")},
                {"appKey", appKey}, {"salt", salt}, {"sign", sign}, {"signType", "v3"}, {"curtime", curtime}
            });
            var res = HttpHelper.Request("https://openapi.youdao.com/api", "POST",
                new Dictionary<string, string> { { "Content-Type", "application/x-www-form-urlencoded" } }, body, 12000, proxyUrl);
            var data = JsonUtil.DeserializeDict(res.Text);
            string errCode = JsonUtil.GetStr(data, "errorCode");
            if (errCode != "0") throw new Exception("有道翻译错误 (Code " + errCode + ")");
            var arr = data.ContainsKey("translation") ? data["translation"] as object[] : null;
            string outText = arr != null ? string.Join("\n", Array.ConvertAll(arr, x => Convert.ToString(x))) : "";
            sw.Stop();
            return new Dictionary<string, object> { { "text", outText }, { "latencyMs", (int)sw.ElapsedMilliseconds } };
        }
    }
}
