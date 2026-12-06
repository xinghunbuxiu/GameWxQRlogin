import { useEffect, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";

type SiteIntegration = {
  id: string;
  origin: string;
  exchangeEndpoint: string;
  sessionBootstrapEndpoint: string;
  createdAt: number;
  updatedAt: number;
  version: number;
};

function parseHttpsEndpoint(value: string, label: string): URL {
  let parsed: URL;
  try {
    parsed = new URL(value.trim());
  } catch {
    throw new Error(label + "格式无效。");
  }
  if (parsed.protocol !== "https:" || !parsed.hostname || parsed.username || parsed.password || parsed.search || parsed.hash) {
    throw new Error(label + "必须是无凭据、无查询参数和片段的 HTTPS 固定地址。");
  }
  const host = parsed.hostname.toLowerCase();
  const privateIpv4 = /^(10\.|127\.|192\.168\.|169\.254\.|172\.(1[6-9]|2[0-9]|3[01])\.)/.test(host);
  const ipLiteral = host.startsWith("[") || /^\d{1,3}(?:\.\d{1,3}){3}$/.test(host);
  if (host === "localhost" || host.endsWith(".localhost") || host.endsWith(".local") || host.endsWith(".internal") || privateIpv4 || ipLiteral) {
    throw new Error(label + "必须使用公开 DNS 域名，不能指向本机、IP 字面量或私有网络地址。");
  }
  return parsed;
}

function normalizeOrigin(value: string): string {
  const parsed = parseHttpsEndpoint(value, "网站 Origin");
  if (parsed.pathname !== "/" || parsed.search || parsed.hash) {
    throw new Error("网站 Origin 只能填写协议、主机名和端口，不能包含路径。");
  }
  return parsed.origin;
}

export default function IntegrationSettings() {
  const [origin, setOrigin] = useState("");
  const [exchangeEndpoint, setExchangeEndpoint] = useState("");
  const [sessionBootstrapEndpoint, setSessionBootstrapEndpoint] = useState("");
  const [integrations, setIntegrations] = useState<SiteIntegration[]>([]);
  const [message, setMessage] = useState("集成配置由 GamePilot 原生进程保存和校验，不保存在网页 localStorage。");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let active = true;
    void invoke<SiteIntegration[]>("list_site_integrations")
      .then(records => {
        if (!active) return;
        setIntegrations(records);
        setMessage("已从 GamePilot 原生配置目录加载网站集成。");
      })
      .catch(error => {
        if (active) setMessage("读取原生网站集成失败：" + String(error));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => { active = false; };
  }, []);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    setSaving(true);
    try {
      const normalizedOrigin = normalizeOrigin(origin);
      const exchange = parseHttpsEndpoint(exchangeEndpoint, "票据兑换接口");
      if (exchange.pathname === "/") throw new Error("票据兑换接口必须填写明确的 API 路径。");
      const bootstrap = parseHttpsEndpoint(sessionBootstrapEndpoint, "会话建立接口");
      if (bootstrap.origin !== normalizedOrigin) {
        throw new Error("会话建立接口必须与网站 Origin 同源，避免把一次性挑战发送到其他站点。");
      }
      if (bootstrap.pathname === "/") throw new Error("会话建立接口必须填写明确的 API 路径。");

      const updated = await invoke<SiteIntegration[]>("save_site_integration", {
        input: {
          origin: normalizedOrigin,
          exchangeEndpoint: exchange.toString(),
          sessionBootstrapEndpoint: bootstrap.toString(),
        },
      });
      setIntegrations(updated);
      setOrigin("");
      setExchangeEndpoint("");
      setSessionBootstrapEndpoint("");
      setMessage("配置已由 Rust 原生进程保存。当前仅完成可信配置登记，尚未执行票据兑换或 WebView 会话建立。");
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  };

  const remove = async (id: string) => {
    try {
      const updated = await invoke<SiteIntegration[]>("delete_site_integration", { id });
      setIntegrations(updated);
      setMessage("已从 GamePilot 原生配置中删除该网站集成。");
    } catch (error) {
      setMessage("删除网站集成失败：" + String(error));
    }
  };

  return <section className="panel browser-integrations">
    <details>
      <summary>网站授权集成配置 <span>仅登记已明确合作的网站后端</span></summary>
      <p className="browser-integration-intro">每个网站必须自行实现授权完成后的服务端票据签发与单次兑换。GamePilot 不会从网页跳转地址自动推断接口，也不会伪造微信环境。</p>
      <form className="browser-integration-form" onSubmit={save}>
        <label>网站 Origin（HTTPS）<input value={origin} onChange={event => setOrigin(event.target.value)} placeholder="https://app.example.com" required /></label>
        <label>服务端票据兑换接口（HTTPS）<input value={exchangeEndpoint} onChange={event => setExchangeEndpoint(event.target.value)} placeholder="https://api.example.com/gamepilot/handoff/exchange" required /></label>
        <label>同源会话建立接口（HTTPS POST）<input value={sessionBootstrapEndpoint} onChange={event => setSessionBootstrapEndpoint(event.target.value)} placeholder="https://app.example.com/gamepilot/session/bootstrap" required /></label>
        <button className="secondary" type="submit" disabled={saving}>{saving ? "保存中…" : "保存网站集成"}</button>
      </form>
      <div className="browser-integration-list">
        {loading ? <p className="browser-empty">正在读取原生网站集成配置…</p> : integrations.length === 0 ? <p className="browser-empty">尚未登记网站集成。没有明确合作的后端时，不会尝试兑换授权票据。</p> : integrations.map(item => <div className="browser-integration-item" key={item.id}>
          <div><b>{item.origin}</b><small>配置版本：v{item.version}</small><small>兑换：{item.exchangeEndpoint}</small><small>建会话：{item.sessionBootstrapEndpoint}</small></div>
          <button className="browser-record-remove" type="button" onClick={() => void remove(item.id)}>删除</button>
        </div>)}
      </div>
      <p className="browser-integration-status">{message}</p>
      <p className="browser-integration-warning">安全边界：配置保存在 GamePilot 原生配置目录，由 Rust 进程重新校验；前端仅传递登记字段。此功能仍不代表用户已登录，也不代表原生票据兑换、Cookie 安装或网站会话验证已经实现。</p>
    </details>
  </section>;
}
