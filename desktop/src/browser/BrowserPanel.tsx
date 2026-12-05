import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Bookmark, ExternalLink, Forward, Globe2, History, RefreshCw, Share2, Star, Trash2, ArrowLeft } from "lucide-react";
import {
  addBookmark,
  classifyNavigation,
  createSharePayload,
  listBookmarks,
  listHistory,
  recordVisit,
  removeBookmark,
  siteProfileId,
} from "./storage";
import type { BrowserBookmark, BrowserHistoryEntry } from "./types";

export default function BrowserPanel() {
  const [address, setAddress] = useState("https://example.com");
  const [bookmarks, setBookmarks] = useState<BrowserBookmark[]>(() => listBookmarks());
  const [history, setHistory] = useState<BrowserHistoryEntry[]>(() => listHistory());
  const [message, setMessage] = useState("输入网址，在独立原生 WebView 窗口中打开网页。");
  const [busy, setBusy] = useState(false);
  const [windowLabel, setWindowLabel] = useState<string | null>(null);
  const [activeList, setActiveList] = useState<"bookmarks" | "history">("bookmarks");
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<{ label: string; url: string }>("gamepilot://browser-page-load", event => {
      if (event.payload.label !== windowLabel) return;
      const target = classifyNavigation(event.payload.url);
      if (target.kind !== "web") return;
      setAddress(target.url);
      recordVisit({
        title: new URL(target.url).hostname,
        url: target.url,
        profileId: siteProfileId(target.url),
      });
      setHistory(listHistory());
    }).then(stop => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [windowLabel]);

  const canShare = useMemo(() => {
    try { createSharePayload("GamePilot", address); return true; } catch { return false; }
  }, [address]);

  const navigate = async (raw = address) => {
    const target = classifyNavigation(raw);
    if (target.kind !== "web") {
      setMessage(target.kind === "blocked" ? target.reason ?? "不支持此地址。" : "此类链接需要系统外部链接适配器，当前版本暂不处理。");
      return;
    }
    setBusy(true);
    setMessage("正在打开网页…");
    try {
      const label = await invoke<string>("open_browser_url", { url: target.url });
      setWindowLabel(label);
      setAddress(target.url);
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
      setMessage("已复制安全处理后的网页链接，可以粘贴分享。");
    } catch (error) {
      setMessage("分享链接不可用：" + String(error));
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
        <div className="browser-capability-note"><b>当前实现边界</b><span>桌面端首个网页窗口已接入。每个起始网站使用独立原生配置档（Windows WebView2 101+、macOS 14+）；Linux/Android 的隔离适配、微信 OAuth 回调、弹窗、上传下载和原生分享仍待实现。</span></div>
      </section>
    </div>
  </div>;
}
