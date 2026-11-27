"use strict";
const $ = (id) => document.getElementById(id);
const query = new URLSearchParams(location.search);
const lanIp = query.get("lan_ip") || location.hostname;
const urlToken = query.get("token");
if (urlToken) localStorage.setItem("mc-node-token", urlToken);
const state = { token: localStorage.getItem("mc-node-token") || "", timer: null, logTimer: null, logId: null, fileId: null, filePath: "" };
$("token").value = state.token;
$("token").addEventListener("change", () => {
state.token = $("token").value.trim();
localStorage.setItem("mc-node-token", state.token);
load();
});
function h(tag, props, ...children) {
const el = document.createElement(tag);
for (const [key, value] of Object.entries(props || {})) {
if (value == null || value === false) continue;
if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
else if (key === "class") el.className = value;
else el.setAttribute(key, value === true ? "" : value);
}
for (const child of children.flat()) {
if (child == null || child === false) continue;
el.append(child instanceof Node ? child : document.createTextNode(String(child)));
}
return el;
}
let toastTimer = null;
function toast(message, error = false) {
const box = $("toast");
box.textContent = message;
box.hidden = false;
box.className = error ? "toast error" : "toast";
clearTimeout(toastTimer);
toastTimer = setTimeout(() => { box.hidden = true; }, 3200);
}
function copy(text) {
const box = document.createElement("textarea");
box.value = text;
box.style.cssText = "position:fixed;opacity:0";
document.body.append(box);
box.select();
document.execCommand("copy");
box.remove();
}
async function api(method, path, body, raw = false) {
const headers = { Authorization: `Bearer ${state.token}` };
if (body !== undefined) headers["Content-Type"] = raw ? "text/plain; charset=utf-8" : "application/json";
const response = await fetch(path, {
method, headers,
body: body === undefined ? undefined : raw ? body : JSON.stringify(body),
});
const text = await response.text();
let value;
try { value = JSON.parse(text); } catch { value = text; }
if (!response.ok) throw new Error((value && value.error) || `HTTP ${response.status}`);
return value;
}
async function act(method, path, body, message, done) {
try {
const reply = await api(method, path, body);
toast(message || "完成");
await load();
return reply;
} catch (error) {
toast(error.message, true);
return null;
}
}
function render(status) {
const list = $("list");
list.replaceChildren();
const summary = $("summary");
summary.replaceChildren();
const instances = status.instances || [];
const running = instances.filter((i) => i.phase === "running").length;
for (const [label, value] of [["实例总数", instances.length], ["运行中", running], ["节点版本", status.version || "-"]]) {
summary.append(h("div", { class: "stat" }, h("span", {}, label), h("strong", {}, String(value))));
}
if (!instances.length) {
list.append(h("div", { class: "empty" }, "还没有实例，点右上角「新建实例」开始。"));
return;
}
for (const item of instances) {
const on = item.phase === "running";
const id = encodeURIComponent(item.id);
const address = `${lanIp}:${item.game_port}`;
const card = h("article", { class: "card" },
h("div", { class: "card-head" },
h("div", {}, h("h3", {}, item.name || item.id), h("div", { class: "meta" }, `游戏地址 ${address}`)),
h("span", { class: on ? "badge on" : "badge off" }, on ? "运行中" : "已停止"),
),
h("div", { class: "meta" }, on ? `已运行 ${duration(item.started_at)}` : "服务端未启动"),
h("div", { class: "card-actions" },
h("button", { class: on ? "ghost" : "primary", onclick: () => act("POST", `/api/instances/${id}/${on ? "stop" : "start"}`, undefined, on ? "已发送停止" : "已启动") }, on ? "停止" : "启动"),
h("button", { onclick: () => act("POST", `/api/instances/${id}/restart`, undefined, "已重启") }, "重启"),
h("button", { onclick: () => openLog(item) }, "日志"),
h("button", { onclick: () => openFiles(item) }, "文件"),
h("button", { class: "ghost", onclick: () => { copy(address); toast(`游戏地址已复制：${address}`); } }, "游戏地址"),
h("button", { class: "ghost", onclick: () => {
if (confirm(`删除实例「${item.name}」及其全部世界数据？不可恢复。`)) act("DELETE", `/api/instances/${id}`, undefined, "已删除");
} }, "删除"),
),
);
list.append(card);
}
}
function duration(started) {
if (!started) return "";
const seconds = Math.max(0, Math.floor(Date.now() / 1000) - Number(started));
if (seconds < 60) return `${seconds} 秒`;
if (seconds < 3600) return `${Math.floor(seconds / 60)} 分钟`;
if (seconds < 86400) return `${Math.floor(seconds / 3600)} 小时`;
return `${Math.floor(seconds / 86400)} 天`;
}
async function load() {
try {
const status = await api("GET", "/api/status");
render(status);
$("notice").hidden = true;
} catch (error) {
$("notice").hidden = false;
const hint = /令牌|token|401/i.test(error.message)
? "请在顶部输入 App 标题栏显示的令牌，或用「复制访问链接」生成的地址打开。"
: "请确认节点已启动、手机与电脑在同一 Wi-Fi。";
$("notice").textContent = `连接节点失败：${error.message}。${hint}`;
}
}
$("refresh").addEventListener("click", load);
$("new").addEventListener("click", () => $("createDialog").showModal());
$("createForm").addEventListener("submit", async (event) => {
event.preventDefault();
const form = new FormData($("createForm"));
const payload = {
name: form.get("name"),
motd: form.get("motd"),
game_mode: form.get("game_mode"),
difficulty: form.get("difficulty"),
max_players: Number(form.get("max_players")),
view_distance: Number(form.get("view_distance")),
online_mode: form.has("online_mode"),
autostart: form.has("autostart"),
};
$("createDialog").close();
await act("POST", "/api/instances", payload, "实例已创建");
});
$("refresh").before(h("button", { class: "ghost", onclick: () => {
const link = `http://${lanIp}:8081/?token=${encodeURIComponent(state.token)}`;
copy(link);
toast(`访问链接已复制：${link}`);
} }, "复制访问链接"));
async function openLog(item) {
state.logId = item.id;
$("logTitle").textContent = `${item.name} · 日志`;
$("logDialog").showModal();
const refresh = async () => {
try {
const data = await api("GET", `/api/instances/${encodeURIComponent(state.logId)}/logs?limit=400`);
const body = $("logBody");
body.textContent = (data.lines || []).join("\n");
body.scrollTop = body.scrollHeight;
} catch (error) { toast(error.message, true); }
};
clearInterval(state.logTimer);
await refresh();
state.logTimer = setInterval(refresh, 2000);
}
$("logClose").addEventListener("click", () => { clearInterval(state.logTimer); $("logDialog").close(); });
async function openFiles(item) {
state.fileId = item.id;
state.filePath = "pumpkin.toml";
$("fileTitle").textContent = `${item.name} · 文件管理`;
$("filePath").value = state.filePath;
$("fileDialog").showModal();
await refreshFiles("");
await loadFile();
}
$("fileClose").addEventListener("click", () => $("fileDialog").close());
async function refreshFiles(path) {
const box = $("fileList");
box.replaceChildren();
try {
const data = await api("GET", `/api/instances/${encodeURIComponent(state.fileId)}/files?path=${encodeURIComponent(path)}`);
for (const entry of data.items) {
box.append(h("button", {
onclick: () => {
if (entry.dir) refreshFiles(entry.path);
else { state.filePath = entry.path; $("filePath").value = entry.path; loadFile(); }
},
}, entry.dir ? "📁 " : "📄 ", entry.name));
}
} catch (error) { toast(error.message, true); }
}
async function loadFile() {
const path = $("filePath").value.trim() || "pumpkin.toml";
try {
const data = await api("GET", `/api/instances/${encodeURIComponent(state.fileId)}/file?path=${encodeURIComponent(path)}`);
$("fileBody").value = data.content || "";
state.filePath = path;
$("fileStatus").textContent = path;
} catch (error) { toast(error.message, true); }
}
$("fileLoad").addEventListener("click", loadFile);
$("fileSave").addEventListener("click", async () => {
const path = $("filePath").value.trim() || state.filePath;
try {
await api("PUT", `/api/instances/${encodeURIComponent(state.fileId)}/file?path=${encodeURIComponent(path)}`, $("fileBody").value, true);
$("fileStatus").textContent = "已保存（部分设置需重启实例生效）";
toast("文件已保存");
} catch (error) { toast(error.message, true); }
});
load();
state.timer = setInterval(() => { if ($("createDialog").open || $("fileDialog").open) return; load(); }, 3000);