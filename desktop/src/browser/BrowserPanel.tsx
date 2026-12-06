import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Bookmark, ExternalLink, Forward, Globe2, History, RefreshCw, Share2, Star, Trash2, ArrowLeft } from "lucide-react";
import {
  addBookmark,
  classifyNavigation,
  clearHistory,
  clearHistoryForProfile,
  clearSiteProfiles,
  createSharePayload,
  listBookmarks,
  listHistory,
  recordVisit,
  removeBookmark,
  sanitizeHistoryUrl,
  siteProfileId,
} from "./storage";
import type { BrowserBookmark, BrowserHistoryEntry } from "./types";
import IntegrationSettings from "./IntegrationSettings";

export default function BrowserPanel() {
  const [address, setAddress] = useState("https://example.com");
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>(() => listBookmarks());
  const [history, setHistory] = useState<BrowserHistoryEntry[]>(() => listHistory());
  const [message, setMessage] = useState("输入网址，在独立原生 WebView 窗口中打开网页。");
  const [busy, setBusy] = useState(false);
  const [windowLabel, setWindowLabel] = useState<string | null>(null);
  const [siteWindowLabels, setSiteWindowLabels] = useState<string[]>([]);
  const [profileOrigin, setProfileOrigin] = useState<string | null>(null);
  const [activeList, setActiveList] = useState<"bookmarks" | "history">("bookmarks");
  const handleExternalLink = useCallback((rawUrl: string) => {
    let scheme = "";
    try { scheme = new URL(rawUrl).protocol.replace(/:$/, "").toLowerCase(); }
    catch {
      setMessage("外部链接格式无效，已拦截。");
      return;
    }
    if (!["mailto", "tel", "weixin"].includes(scheme)) {
      setMessage(`已拦截不受信任的外部协议：${scheme || "unknown"}。`);
      return;
    }
    if (!window.confirm(`网页请求调用系统应用（${scheme}）：\\n${rawUrl}\\n\\n是否继续？`)) {
      setMessage("已取消外部应用跳转。");
      return;
    }
    void invoke("open_external_url", { url: rawUrl })
      .then(() => setMessage(scheme === "weixin" ? "已请求系统打开官方微信客户端。" : "已交给系统默认应用处理。"))
      .catch(error => setMessage("外部应用打开失败：" + String(error)));
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const attach = <T,>(eventName: string, handler: (payload: T) => void) => {
      void listen<T>(eventName, event => handler(event.payload)).then(stop => {
        if (disposed) stop();
        else unlisteners.push(stop);
      });
    };
    attach<{ label: string; url: string }>("gamepilot://browser-page-load", payload => {
      if (!siteWindowLabels.includes(payload.label)) return;
      const target = classifyNavigation(payload.url);
      if (target.kind !== "web") return;
      setAddress(target.url);
      recordVisit({
        title: new URL(target.url).hostname,
        url: target.url,
        profileId: siteProfileId(profileOrigin ?? target.url),
      });
      setHistory(listHistory());
    });
    attach<{ label: string; status: string }>("gamepilot://browser-oauth-result", payload => {
      if (!siteWindowLabels.includes(payload.label)) return;
      const messages: Record<string, string> = {
        validated: "网站 OAuth 回调已通过 state 和回调地址校验；接下来由目标网站自己的后端兑换授权码并建立登录态。",
        expired: "网站 OAuth 授权已超时，请重新发起授权。",
        state_mismatch: "网站 OAuth 回调 state 不匹配，已拒绝本次回调。",
        provider_error: "身份提供方返回授权错误。",
        missing_code: "OAuth 回调缺少授权码，已拒绝本次回调。",
        handoff_received: "已收到网站返回凭据并通过本地校验；但服务端兑换和原始 WebView 登录态建立尚未实现，当前不能视为登录成功。",
        session_established: "网站已在原始 WebView 中完成会话建立。",
      };
      setMessage(messages[payload.status] ?? "检测到 OAuth 回调，但校验未通过。");
    });
    attach<{ label: string; requestId: string; url: string }>("gamepilot://browser-external-link", payload => {
      if (!siteWindowLabels.includes(payload.label)) return;
      const target = classifyNavigation(payload.url);
      if (target.kind !== "external") {
        setMessage("外部链接类型无效，已拦截。");
        return;
      }
      const scheme = new URL(target.url).protocol.replace(/:$/, "");
      if (!window.confirm(`网页请求调用系统应用（${scheme}）。\\n是否继续？`)) {
        setMessage("已取消外部应用跳转。");
        return;
      }
      void invoke<string>("open_browser_popup_request", {
        sourceLabel: payload.label,
        requestId: payload.requestId,
      }).then(result => {
        setMessage(result === "external" ? "已请求系统应用打开外部链接。" : "外部链接请求已处理。");
      }).catch(error => setMessage("外部应用打开失败：" + String(error)));
    });
    attach<{ label: string; requestId: string; url: string }>("gamepilot://browser-popup-request", payload => {
      if (!siteWindowLabels.includes(payload.label)) return;
      const target = classifyNavigation(payload.url);
      if (target.kind === "blocked") {
        setMessage(target.reason ?? "网页弹窗目标无效，已拦截。");
        return;
      }
      const prompt = target.kind === "external"
        ? `网页请求调用系统应用（${new URL(target.url).protocol.replace(/:$/, "")}）。\\n是否继续？`
        : `网页请求打开新窗口：\\n${target.url}\\n\\n是否在 GamePilot 新窗口中打开？`;
      if (!window.confirm(prompt)) {
        setMessage("已取消网页弹窗。");
        return;
      }
      void invoke<string>("open_browser_popup_request", {
        sourceLabel: payload.label,
        requestId: payload.requestId,
      }).then(label => {
        if (label === "external") {
          setMessage("已交给系统默认应用处理外部链接。");
          return;
        }
        setWindowLabel(label);
        setSiteWindowLabels(current => current.includes(label) ? current : [...current, label]);
        setAddress(sanitizeHistoryUrl(target.url));
        setMessage("已在独立窗口中打开网页弹窗，并沿用来源网站的会话配置档。");
      }).catch(error => setMessage("打开网页弹窗失败：" + String(error)));
    });
    attach<{ label: string; url: string; success: boolean; message: string; path?: string }>("gamepilot://browser-download", payload => {
      if (!siteWindowLabels.includes(payload.label)) return;
      setMessage(payload.path ? `${payload.message}：${payload.path}` : payload.message);
    });
    return () => {
      disposed = true;
      unlisteners.forEach(stop => stop());
    };
  }, [siteWindowLabels, profileOrigin, handleExternalLink]);

  const canShare = useMemo(() => {
    try { createSharePayload("GamePilot", address); return true; } catch { return false; }
  }, [address]);

  const navigate = async (raw = address) => {
    const target = classifyNavigation(raw);
    if (target.kind === "external") {
      handleExternalLink(target.url);
      return;
    }
    if (target.kind === "blocked") {
      setMessage(target.reason ?? "不支持此地址。");
      return;
    }
    setBusy(true);
    setMessage("正在打开网页…");
    try {
      const label = await invoke<string>("open_browser_url", { url: target.url });
      setWindowLabel(label);
      setSiteWindowLabels([label]);
      setProfileOrigin(new URL(target.url).origin);
      setAddress(sanitizeHistoryUrl(target.url));
      const profileId = siteProfileId(target.url);
      recordVisit({ title: new URL(target.url).hostname, url: target.url, profileId });
      setHistory(listHistory());
      setMessage("网页已在 GamePilot 原生 WebView 窗口中打开。");
    } catch (error) {
      setMessage("打开网页失败：" + String(error));
    } finally {
      setBusy(false);
    }
  };

  const bookmarkCurrent = () => {
    try {
      const url = classifyNavigation(address);
      if (url.kind !== "web") throw new Error("只能收藏 HTTP 或 HTTPS 网页。");
      addBookmark(new URL(url.url).hostname, url.url);
      setBookmarks(listBookmarks());
      setMessage("已添加书签。");
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    }
  };

  const shareCurrent = async () => {
    try {
      const payload = createSharePayload("GamePilot 网页", address);
      await navigator.clipboard.writeText(payload.url);
      setMessage("已复制安全处理后的网页链接。分享内容已移除授权码、令牌等敏感参数。");
    } catch (error) {
      setMessage("分享链接不可用：" + String(error));
    }
  };

  const clearCurrentSite = async () => {
    const target = classifyNavigation(address);
    if (!profileOrigin && target.kind !== "web") {
      setMessage("请先打开一个 HTTP 或 HTTPS 网站，再清除该网站的数据。");
      return;
    }
    // The page may have redirected to an identity provider. Clear the profile
    // that was created for the starting origin, not the currently displayed URL.
    const origin = profileOrigin ?? new URL(target.url).origin;
    setBusy(true);
    try {
      await invoke("clear_browser_profile", { origin });
      clearHistoryForProfile(siteProfileId(origin));
      setHistory(listHistory());
      setWindowLabel(null);
      setSiteWindowLabels([]);
      setProfileOrigin(null);
      setMessage(`已清除 ${origin} 的 Cookie、LocalStorage、SessionStorage、IndexedDB、缓存和 Service Worker 数据。重新访问会创建全新的会话。`);
    } catch (error) {
      setMessage("清除网站数据失败：" + String(error));
    } finally {
      setBusy(false);
    }
  };

  const clearAllSiteData = async () => {
    if (!window.confirm("这将关闭所有 GamePilot 网页窗口，并清除所有网站的登录状态、Cookie、存储和缓存。书签会保留。是否继续？")) return;
    setBusy(true);
    try {
      const removed = await invoke<number>("clear_all_browser_profiles");
      clearHistory();
      clearSiteProfiles();
      setHistory([]);
      setWindowLabel(null);
      setSiteWindowLabels([]);
      setProfileOrigin(null);
      setMessage(`已删除 ${removed} 个网站配置档。所有网站需要重新登录；书签已保留。`);
    } catch (error) {
      setMessage("批量清除网站数据失败：" + String(error));
    } finally {
      setBusy(false);
    }
  };

  const remove = (item: BrowserBookmark) => {
    removeBookmark(item.id);
    setBookmarks(listBookmarks());
  };

  return <div className="browser-workspace">
    <div className="browser-toolbar panel">
      <div className="browser-address-row">
        <button className="browser-icon-button" title="后退" disabled={!windowLabel} onClick={() => windowLabel && void invoke("browser_back", { label: windowLabel }).catch(e => setMessage(String(e)))}><ArrowLeft size={17}/></button>
        <button className="browser-icon-button" title="前进" disabled={!windowLabel} onClick={() => windowLabel && void invoke("browser_forward", { label: windowLabel }).catch(e => setMessage(String(e)))}><Forward size={17}/></button>
        <button className="browser-icon-button" title="刷新" disabled={!windowLabel} onClick={() => windowLabel && void invoke("browser_reload", { label: windowLabel }).catch(e => setMessage(String(e)))}><RefreshCw size={16}/></button>
        <form className="browser-address-form" onSubmit={event => { event.preventDefault(); void navigate(); }}>
          <Globe2 size={16}/>
          <input aria-label="网址" value={address} onChange={event => setAddress(event.target.value)} placeholder="输入网址，例如 https://example.com" />
          <button className="primary" type="submit" disabled={busy}>{busy ? "打开中…" : "访问"}</button>
        </form>
        <button className="browser-icon-button" title="添加书签" onClick={bookmarkCurrent}><Star size={17}/></button>
        <button className="browser-icon-button" title="分享网页" disabled={!canShare} onClick={() => void shareCurrent()}><Share2 size={17}/></button>
      </div>
      <div className="browser-message"><span className="browser-status-dot"/>{message}</div>
    </div>
    <div className="browser-content-grid">
      <section className="panel browser-library">
        <div className="browser-list-tabs">
          <button className={activeList === "bookmarks" ? "selected" : ""} onClick={() => setActiveList("bookmarks")}><Bookmark size={14}/>书签</button>
          <button className={activeList === "history" ? "selected" : ""} onClick={() => setActiveList("history")}><History size={14}/>历史</button>
        </div>
        {activeList === "bookmarks" ? <div className="browser-records">
          {bookmarks.length === 0 && <p className="browser-empty">还没有书签。打开网页后点击星标即可收藏。</p>}
          {bookmarks.map(item => <div className="browser-record" key={item.id}>
            <button className="browser-record-main" onClick={() => { setAddress(item.url); void navigate(item.url); }}><b>{item.title}</b><small>{item.url}</small></button>
            <button className="browser-record-remove" title="删除书签" onClick={() => remove(item)}><Trash2 size={14}/></button>
          </div>)}
        </div> : <div className="browser-records">
          {history.length === 0 && <p className="browser-empty">浏览记录会保存在本机，不会上传到云端。</p>}
          {history.map(item => <div className="browser-record" key={item.id}>
            <button className="browser-record-main" onClick={() => { setAddress(item.url); void navigate(item.url); }}><b>{item.title}</b><small>{item.url}</small></button>
            <span className="browser-record-time">{new Date(item.visitedAt).toLocaleDateString()}</span>
          </div>)}
        </div>}
      </section>
      <section className="panel browser-launch-card">
        <div className="browser-launch-icon"><Globe2 size={26}/></div>
        <h2>第三方网页浏览</h2>
        <p>网页使用系统原生 WebView 渲染，不通过 iframe 嵌入。页面 JavaScript 由对应平台 WebView 执行。</p>
        <button className="secondary" onClick={() => void navigate("https://example.com")}><ExternalLink size={14}/>打开示例网页</button>
        <div className="browser-data-actions">
          <button className="secondary" disabled={busy} onClick={() => void clearCurrentSite()}>清除当前网站数据</button>
          <button className="danger" disabled={busy} onClick={() => void clearAllSiteData()}>清除所有网站数据</button>
        </div>
        <div className="browser-capability-note"><b>微信网页兼容说明</b><span>GamePilot 使用 Windows WebView2 / macOS WKWebView，不是微信内置浏览器。普通 H5，以及网站允许嵌入式 WebView 的 OAuth/Cookie 会话可以运行；要求系统浏览器或真实微信授权的流程尚未接入回跳。依赖微信原生 JS Bridge（WeixinJSBridge）、微信扫码/支付/分享能力，或强制校验 MicroMessenger 的页面，必须通过真实微信客户端完成。我们不会仅伪造 User-Agent 或注入假的微信桥接对象来绕过校验，否则登录和支付可能失败或产生安全风险。</span></div>
      </section>
    </div>
    <IntegrationSettings />
  </div>;
}
