//! MC Node 面板前端：实例管理 + 日志 + 文件管理。
//! 关键点：全部交互用自绘弹窗实现，不依赖 WebView 里常被吞掉的 confirm/prompt。

(function () {
  'use strict';

  var state = {
    status: null,
    filesId: '',
    filesName: '',
    dir: '',
    editing: null
  };

  function $(id) {
    return document.getElementById(id);
  }

  function show(node) {
    if (node) {
      node.classList.remove('hidden');
    }
  }

  function hide(node) {
    if (node) {
      node.classList.add('hidden');
    }
  }

  function toast(message, isError) {
    var box = $('toast');
    box.textContent = message;
    box.className = 'toast' + (isError ? ' error' : '');
    window.clearTimeout(toast.timer);
    toast.timer = window.setTimeout(function () {
      hide(box);
    }, 3600);
  }

  // 0.2.2 起面板免令牌：不读写 localStorage、不从 URL 取 token。
  function initLan() {
    var params = new URLSearchParams(window.location.search);
    var lanIp = params.get('lan_ip') || '';
    if (lanIp) {
      var port = window.location.port || '8081';
      setLan('http://' + lanIp + ':' + port + '/');
    }
  }

  function setLan(url) {
    var node = $('lan-url');
    window.__lanUrl = url || '';
    if (url) {
      node.textContent = '局域网 ' + url;
      node.dataset.url = url;
    } else {
      node.textContent = '未能获取局域网地址';
      node.dataset.url = '';
    }
  }

  async function api(method, path, body, asText) {
    var options = { method: method, headers: {} };
    if (body !== undefined && body !== null) {
      if (asText) {
        options.headers['Content-Type'] = 'text/plain; charset=utf-8';
        options.body = body;
      } else {
        options.headers['Content-Type'] = 'application/json';
        options.body = JSON.stringify(body);
      }
    }
    var response = await fetch(path, options);
    var text = await response.text();
    var data = null;
    try {
      data = text ? JSON.parse(text) : null;
    } catch (error) {
      data = { raw: text };
    }
    if (!response.ok) {
      var message = data && data.error ? data.error : 'HTTP ' + response.status;
      throw new Error(message);
    }
    return data;
  }

  /* ---------------- 自绘弹窗 ---------------- */

  function ask(options) {
    return new Promise(function (resolve) {
      var modal = $('modal');
      $('modal-title').textContent = options.title || '请确认';
      $('modal-message').textContent = options.message || '';

      var input = $('modal-input');
      if (options.input) {
        input.value = options.value || '';
        input.placeholder = options.placeholder || '';
        show(input);
      } else {
        input.value = '';
        hide(input);
      }

      var okButton = $('modal-ok');
      var cancelButton = $('modal-cancel');
      okButton.textContent = options.confirmText || '确定';
      okButton.className = options.danger ? 'danger' : 'primary';
      if (options.onlyOk) {
        hide(cancelButton);
      } else {
        show(cancelButton);
      }

      function close(result) {
        hide(modal);
        okButton.onclick = null;
        cancelButton.onclick = null;
        modal.onclick = null;
        input.onkeydown = null;
        resolve(result);
      }

      okButton.onclick = function () {
        close(options.input ? input.value.trim() : true);
      };
      cancelButton.onclick = function () {
        close(null);
      };
      modal.onclick = function (event) {
        if (event.target === modal) {
          close(null);
        }
      };
      input.onkeydown = function (event) {
        if (event.key === 'Enter') {
          close(input.value.trim());
        }
      };

      show(modal);
      if (options.input) {
        input.focus();
        input.select();
      }
    });
  }

  function confirmBox(title, message, danger) {
    return ask({ title: title, message: message, danger: danger, confirmText: danger ? '删除' : '确定' });
  }

  /* ---------------- 概览与实例列表 ---------------- */

  function statCard(label, value) {
    var card = document.createElement('div');
    card.className = 'stat';
    var labelNode = document.createElement('span');
    labelNode.className = 'stat-label';
    labelNode.textContent = label;
    var valueNode = document.createElement('strong');
    valueNode.className = 'stat-value';
    valueNode.textContent = value === undefined || value === null ? '-' : String(value);
    card.appendChild(labelNode);
    card.appendChild(valueNode);
    return card;
  }

  function renderStatus(status) {
    state.status = status || {};
    $('version').textContent = 'v' + (state.status.version || '-');

    var stats = $('overview');
    stats.innerHTML = '';
    stats.appendChild(statCard('实例总数', state.status.total || 0));
    stats.appendChild(statCard('运行中', state.status.running || 0));
    stats.appendChild(statCard('引擎', state.status.engine || 'Pumpkin'));

    var items = state.status.instances || [];
    var list = $('instances');
    list.innerHTML = '';
    $('instances-count').textContent = items.length + ' 个实例';

    if (!items.length) {
      var empty = document.createElement('p');
      empty.className = 'empty';
      empty.textContent = '还没有实例，先在上方「新建实例」里创建一个。';
      list.appendChild(empty);
      return;
    }
    items.forEach(function (item) {
      list.appendChild(instanceCard(item));
    });
  }

  function instanceCard(item) {
    var card = document.createElement('div');
    card.className = 'instance';

    var head = document.createElement('div');
    head.className = 'instance-head';

    var name = document.createElement('strong');
    name.className = 'instance-name';
    name.textContent = item.name || item.id;
    head.appendChild(name);

    var phase = document.createElement('span');
    phase.className = 'pill ' + (item.phase === 'running' ? 'running' : 'stopped');
    phase.textContent = item.phase === 'running' ? '运行中' : '已停止';
    head.appendChild(phase);

    card.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'instance-meta';
    meta.textContent = 'ID ' + item.id
      + ' · 游戏端口 ' + (item.game_port === undefined ? '-' : item.game_port)
      + ' · API 端口 ' + (item.api_port === undefined ? '-' : item.api_port);
    card.appendChild(meta);

    var actions = document.createElement('div');
    actions.className = 'instance-actions';

    actionButton(actions, '启动', 'primary', function () {
      act(item.id, 'start');
    });
    actionButton(actions, '停止', 'ghost', function () {
      act(item.id, 'stop');
    });
    actionButton(actions, '重启', 'ghost', function () {
      act(item.id, 'restart');
    });
    actionButton(actions, '控制台', 'primary', function () {
      openConsole(item);
    });
    actionButton(actions, '日志', 'ghost', function () {
      showLogs(item);
    });
    actionButton(actions, '文件', 'primary', function () {
      openFiles(item);
    });
    actionButton(actions, '设置', 'primary', function () {
      openSettings(item);
    });
    actionButton(actions, '删除', 'danger', function () {
      removeInstance(item);
    });

    card.appendChild(actions);
    return card;
  }

  function actionButton(parent, label, variant, handler) {
    var button = document.createElement('button');
    button.type = 'button';
    button.className = variant;
    button.textContent = label;
    button.onclick = function () {
      handler(button);
    };
    parent.appendChild(button);
    return button;
  }

  async function loadStatus() {
    try {
      var status = await api('GET', '/api/status');
      renderStatus(status);
    } catch (error) {
      toast(error.message, true);
    }
  }

  async function loadNet() {
    try {
      var data = await api('GET', '/api/net');
      var urls = (data && data.urls) || [];
      if (urls.length) {
        setLan(urls[0]);
      } else if (!window.__lanUrl) {
        setLan('');
      }
    } catch (error) {
      /* 未登录或接口异常时不影响主流程 */
    }
  }

  async function act(id, action) {
    try {
      await api('POST', '/api/instances/' + encodeURIComponent(id) + '/' + action);
      toast('已' + action + '实例');
      await loadStatus();
    } catch (error) {
      toast(error.message, true);
    }
  }

  async function removeInstance(item) {
    var ok = await confirmBox(
      '删除实例',
      '确定删除「' + (item.name || item.id) + '」？该实例目录（含世界存档、配置、日志）会被一并删除，无法恢复。',
      true
    );
    if (!ok) {
      return;
    }
    try {
      await api('DELETE', '/api/instances/' + encodeURIComponent(item.id));
      toast('实例已删除');
      await loadStatus();
    } catch (error) {
      toast('删除失败：' + error.message, true);
    }
  }

  async function showLogs(item) {
    try {
      var data = await api('GET', '/api/instances/' + encodeURIComponent(item.id) + '/logs?limit=300');
      var text = data && data.text ? data.text : '(暂无日志)';
      if (text.length > 6000) {
        text = text.slice(-6000);
      }
      await ask({ title: '日志 · ' + (item.name || item.id), message: text, onlyOk: true, confirmText: '关闭' });
    } catch (error) {
      toast(error.message, true);
    }
  }

  /* ---------------- 0.2.4 实例控制台 ---------------- */
  // 后端每个实例持有自己的 stdout / stderr 环形缓冲与 stdin 句柄，
  // 这里只做增量拉取（since 游标）+ 命令下发，不做任何本地伪造日志。

  var consoleView = {
    id: '',
    name: '',
    seq: 0,
    timer: null,
    autoScroll: true,
    phase: '',
    busy: false
  };

  function consoleBase() {
    return '/api/instances/' + encodeURIComponent(consoleView.id) + '/console';
  }

  function openConsole(item) {
    consoleView.id = item.id;
    consoleView.name = item.name || item.id;
    consoleView.seq = 0;
    consoleView.phase = '';
    $('console-title').textContent = '控制台 · ' + consoleView.name;
    $('console-meta').textContent = 'ID ' + item.id;
    $('console-output').textContent = '';
    $('console-command').value = '';
    setConsoleDisabled(true);
    setConsolePhase('connecting', null);
    show($('console'));
    pollConsole().then(startConsolePolling);
  }

  function closeConsole() {
    stopConsolePolling();
    consoleView.id = '';
    consoleView.seq = 0;
    hide($('console'));
  }

  function startConsolePolling() {
    stopConsolePolling();
    // 1.2 秒一轮短轮询：延迟够低，又不会把 WebView 和 Node 主线程压满。
    consoleView.timer = window.setInterval(pollConsole, 1200);
  }

  function stopConsolePolling() {
    if (consoleView.timer) {
      window.clearInterval(consoleView.timer);
      consoleView.timer = null;
    }
  }

  async function pollConsole() {
    if (!consoleView.id) {
      return;
    }
    var id = consoleView.id;
    try {
      var data = await api('GET', consoleBase() + '?since=' + consoleView.seq);
      if (id !== consoleView.id) {
        // 期间已切到别的实例，丢弃这次返回，避免串实例。
        return;
      }
      if (!data) {
        return;
      }
      appendConsoleLines(data.lines || []);
      if (typeof data.seq === 'number' && data.seq > consoleView.seq) {
        consoleView.seq = data.seq;
      }
      setConsolePhase(data.phase, data);
    } catch (error) {
      if (id !== consoleView.id) {
        return;
      }
      setConsolePhase('disconnected', null);
      $('console-meta').textContent = '读取失败：' + error.message;
      setConsoleDisabled(true);
    }
  }

  function appendConsoleLines(lines) {
    if (!lines || !lines.length) {
      return;
    }
    var output = $('console-output');
    var stick = consoleView.autoScroll || isConsoleAtBottom(output);
    var fragment = document.createDocumentFragment();
    lines.forEach(function (line) {
      var row = document.createElement('span');
      row.className = 'console-line ' + (line.stream || 'out');
      row.textContent = line.text === '' ? ' ' : String(line.text);
      fragment.appendChild(row);
    });
    output.appendChild(fragment);
    // DOM 节点上限：环形缓冲本身最多 800 行，这里留余量防长时间挂着页面堆积。
    while (output.childNodes.length > 1600) {
      output.removeChild(output.firstChild);
    }
    if (stick) {
      output.scrollTop = output.scrollHeight;
    }
  }

  function isConsoleAtBottom(node) {
    return node.scrollHeight - node.scrollTop - node.clientHeight < 48;
  }

  function setConsolePhase(phase, data) {
    var pill = $('console-state');
    var label = '未知';
    var variant = 'stopped';
    if (phase === 'running') {
      label = '运行中';
      variant = 'running';
    } else if (phase === 'exited') {
      label = '进程已退出';
    } else if (phase === 'stopped') {
      label = '已停止';
    } else if (phase === 'connecting') {
      label = '连接中';
      variant = 'running';
    } else if (phase === 'disconnected') {
      label = '连接断开';
    }
    pill.textContent = label;
    pill.className = 'pill ' + variant;

    var previous = consoleView.phase;
    consoleView.phase = phase;
    if (previous === 'running' && phase === 'exited') {
      toast('实例进程已退出，控制台已断开', true);
    }

    if (data) {
      var bits = ['ID ' + consoleView.id];
      if (data.pid) {
        bits.push('pid ' + data.pid);
      }
      if (data.exit_code !== null && data.exit_code !== undefined) {
        bits.push('exit code ' + data.exit_code);
      }
      bits.push('缓冲 ' + (data.capacity || 800) + ' 行');
      if (data.dropped) {
        bits.push('已滚动丢弃 ' + data.dropped + ' 行');
      }
      $('console-meta').textContent = bits.join(' · ');
      setConsoleDisabled(data.running !== true);
    } else {
      setConsoleDisabled(true);
    }
  }

  function setConsoleDisabled(disabled) {
    var input = $('console-command');
    var send = $('console-send');
    if (!input || !send) {
      return;
    }
    input.disabled = disabled;
    send.disabled = disabled;
    input.placeholder = disabled
      ? '实例未运行，无法发送命令'
      : '输入要写入服务端 stdin 的命令，回车发送（如 list / say hello）';
  }

  async function sendConsoleCommand() {
    if (consoleView.busy || !consoleView.id) {
      return;
    }
    var input = $('console-command');
    var line = input.value.trim();
    if (!line) {
      return;
    }
    consoleView.busy = true;
    try {
      await api('POST', consoleBase(), { line: line });
      input.value = '';
      await pollConsole();
    } catch (error) {
      toast('命令发送失败：' + error.message, true);
    } finally {
      consoleView.busy = false;
    }
  }

  async function clearConsole() {
    if (!consoleView.id) {
      return;
    }
    try {
      var data = await api('POST', consoleBase() + '/clear');
      $('console-output').textContent = '';
      consoleView.seq = data && typeof data.seq === 'number' ? data.seq : 0;
      await pollConsole();
    } catch (error) {
      toast('清空失败：' + error.message, true);
    }
  }

  function toggleConsoleScroll(button) {
    consoleView.autoScroll = !consoleView.autoScroll;
    button.textContent = '自动滚动：' + (consoleView.autoScroll ? '开' : '关');
    if (consoleView.autoScroll) {
      var output = $('console-output');
      output.scrollTop = output.scrollHeight;
    }
  }

  /* ---------------- 0.2.4 明暗主题 ---------------- */
  // 三种模式轮换：跟随系统 → 浅色 → 深色。手动选择写入 localStorage，
  // 重启面板仍生效；所有颜色走 CSS 变量，不加载任何外部字体或 CDN。

  var THEME_KEY = 'mc-node-theme';
  var THEME_MODES = ['system', 'light', 'dark'];
  var THEME_LABELS = { system: '跟随系统', light: '浅色', dark: '深色' };

  function readThemeMode() {
    try {
      var saved = window.localStorage.getItem(THEME_KEY);
      return THEME_MODES.indexOf(saved) >= 0 ? saved : 'system';
    } catch (error) {
      return 'system';
    }
  }

  function systemPrefersDark() {
    return !!(window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches);
  }

  function applyTheme(mode) {
    var next = THEME_MODES.indexOf(mode) >= 0 ? mode : 'system';
    var resolved = next === 'system' ? (systemPrefersDark() ? 'dark' : 'light') : next;
    var root = document.documentElement;
    root.setAttribute('data-theme', resolved);
    root.setAttribute('data-theme-mode', next);
    var button = $('theme-toggle');
    if (button) {
      button.textContent = '主题：' + THEME_LABELS[next];
      button.title = '当前：' + THEME_LABELS[next] + '（点击切换 跟随系统 / 浅色 / 深色）';
    }
    try {
      window.localStorage.setItem(THEME_KEY, next);
    } catch (error) {
      // 隐私模式下 localStorage 不可写：本次会话内仍然生效，只是不持久化。
    }
  }

  function cycleTheme() {
    var current = document.documentElement.getAttribute('data-theme-mode') || readThemeMode();
    var index = THEME_MODES.indexOf(current);
    var next = THEME_MODES[(index + 1) % THEME_MODES.length];
    applyTheme(next);
    toast('主题已切换为' + THEME_LABELS[next]);
  }

  function initTheme() {
    applyTheme(readThemeMode());
    if (!window.matchMedia) {
      return;
    }
    var query = window.matchMedia('(prefers-color-scheme: dark)');
    var onChange = function () {
      if ((document.documentElement.getAttribute('data-theme-mode') || 'system') === 'system') {
        applyTheme('system');
      }
    };
    if (query.addEventListener) {
      query.addEventListener('change', onChange);
    } else if (query.addListener) {
      query.addListener(onChange);
    }
  }

  async function createInstance() {
    var portText = $('new-port').value.trim();
    var gamePort = portText ? Number(portText) : 0;
    if (portText && (!gamePort || gamePort < 1 || gamePort > 65535)) {
      toast('游戏端口必须在 1-65535 之间，留空则自动随机分配', true);
      return;
    }
    var payload = {
      name: $('new-name').value.trim(),
      motd: $('new-motd').value.trim(),
      game_mode: $('new-mode').value,
      difficulty: $('new-difficulty').value,
      max_players: Number($('new-max').value) || 20,
      view_distance: Number($('new-view').value) || 10,
      online_mode: $('new-online').checked,
      autostart: $('new-autostart').checked,
      game_port: gamePort
    };
    if (!payload.name) {
      toast('请填写实例名称', true);
      return;
    }
    try {
      await api('POST', '/api/instances', payload);
      toast('实例已创建');
      $('new-port').value = '';
      $('new-port-hint').textContent = '留空则自动随机分配未占用端口';
      $('new-port-hint').className = 'port-hint';
      await loadStatus();
    } catch (error) {
      toast('创建失败：' + error.message, true);
    }
  }

  async function randomNewPort() {
    try {
      var data = await api('GET', '/api/ports/random');
      $('new-port').value = String(data.port);
      await checkNewPort();
    } catch (error) {
      toast('随机端口失败：' + error.message, true);
    }
  }

  async function checkNewPort() {
    var text = $('new-port').value.trim();
    var hint = $('new-port-hint');
    if (!text) {
      hint.textContent = '留空则自动随机分配未占用端口';
      hint.className = 'port-hint';
      return;
    }
    var port = Number(text);
    if (!port || port < 1 || port > 65535) {
      hint.textContent = '端口必须在 1-65535 之间';
      hint.className = 'port-hint error';
      return;
    }
    try {
      var result = await api('GET', '/api/ports/check?port=' + port);
      if (result && result.ok) {
        hint.textContent = '端口 ' + port + ' 可用';
        hint.className = 'port-hint ok';
      } else {
        hint.textContent = (result && result.reason) || '端口不可用';
        hint.className = 'port-hint error';
      }
    } catch (error) {
      hint.textContent = error.message;
      hint.className = 'port-hint error';
    }
  }

  /* ---------------- 文件管理 ---------------- */

  function instanceBase() {
    return '/api/instances/' + encodeURIComponent(state.filesId);
  }

  function openFiles(item) {
    state.filesId = item.id;
    state.filesName = item.name || item.id;
    state.dir = '';
    state.editing = null;
    $('files-title').textContent = '文件管理 · ' + state.filesName;
    show($('files'));
    hide($('files-editor'));
    loadDir('').catch(function (error) {
      toast(error.message, true);
    });
  }

  function renderCrumb() {
    var crumb = $('files-crumb');
    crumb.innerHTML = '';
    var rootLink = document.createElement('a');
    rootLink.href = '#';
    rootLink.textContent = '根目录';
    rootLink.onclick = function (event) {
      event.preventDefault();
      loadDir('');
    };
    crumb.appendChild(rootLink);
    if (!state.dir) {
      return;
    }
    var parts = state.dir.split('/');
    var walked = '';
    parts.forEach(function (part) {
      walked = walked ? walked + '/' + part : part;
      var separator = document.createElement('span');
      separator.textContent = ' / ';
      crumb.appendChild(separator);
      var link = document.createElement('a');
      var target = walked;
      link.href = '#';
      link.textContent = part;
      link.onclick = function (event) {
        event.preventDefault();
        loadDir(target);
      };
      crumb.appendChild(link);
    });
  }

  async function loadDir(path) {
    var data = await api('GET', instanceBase() + '/files?path=' + encodeURIComponent(path || ''));
    state.dir = (data && data.path) ? data.path : '';
    renderCrumb();
    hide($('files-editor'));

    var list = $('files-list');
    list.innerHTML = '';
    var items = (data && data.items) || [];

    if (state.dir) {
      var up = document.createElement('div');
      up.className = 'file-row up';
      up.innerHTML = '<span class="file-icon">↑</span><span class="file-name">返回上级</span>';
      up.onclick = function () {
        var parent = state.dir.split('/').slice(0, -1).join('/');
        loadDir(parent).catch(function (error) {
          toast(error.message, true);
        });
      };
      list.appendChild(up);
    }

    if (!items.length) {
      var empty = document.createElement('p');
      empty.className = 'empty';
      empty.textContent = '当前目录为空。';
      list.appendChild(empty);
      return;
    }

    items.forEach(function (item) {
      list.appendChild(fileRow(item));
    });
  }

  function formatSize(size) {
    var value = Number(size) || 0;
    if (value < 1024) {
      return value + ' B';
    }
    if (value < 1024 * 1024) {
      return (value / 1024).toFixed(1) + ' KB';
    }
    return (value / 1024 / 1024).toFixed(2) + ' MB';
  }

  function fileRow(item) {
    var row = document.createElement('div');
    row.className = 'file-row';

    var icon = document.createElement('span');
    icon.className = 'file-icon';
    icon.textContent = item.dir ? '📁' : '📄';
    row.appendChild(icon);

    var name = document.createElement('span');
    name.className = 'file-name';
    name.textContent = item.name;
    row.appendChild(name);

    var size = document.createElement('span');
    size.className = 'file-size';
    size.textContent = item.dir ? '' : formatSize(item.size);
    row.appendChild(size);

    var actions = document.createElement('span');
    actions.className = 'file-actions';

    if (item.dir) {
      actionButton(actions, '打开', 'ghost', function () {
        loadDir(item.path).catch(function (error) {
          toast(error.message, true);
        });
      });
    } else {
      actionButton(actions, '编辑', 'ghost', function () {
        openFile(item.path);
      });
    }
    actionButton(actions, '改名', 'ghost', function () {
      renameEntry(item);
    });
    actionButton(actions, '删除', 'danger', function () {
      removeEntry(item);
    });

    row.appendChild(actions);
    return row;
  }

  async function openFile(path) {
    try {
      var data = await api('GET', instanceBase() + '/file?path=' + encodeURIComponent(path));
      state.editing = path;
      $('editor-path').textContent = path + ' · ' + formatSize(data ? data.size : 0);
      $('editor-text').value = data && data.content !== undefined ? data.content : '';
      show($('files-editor'));
      $('editor-text').focus();
    } catch (error) {
      toast('打开失败：' + error.message, true);
    }
  }

  async function saveFile() {
    if (!state.editing) {
      return;
    }
    try {
      await api('PUT', instanceBase() + '/file?path=' + encodeURIComponent(state.editing), $('editor-text').value, true);
      toast('已保存 ' + state.editing);
      await loadDir(state.dir);
      await openFile(state.editing);
    } catch (error) {
      toast('保存失败：' + error.message, true);
    }
  }

  async function renameEntry(item) {
    var name = await ask({
      title: '重命名',
      message: '原名称：' + item.name,
      input: true,
      value: item.name,
      placeholder: '输入新的名称'
    });
    if (!name || name === item.name) {
      return;
    }
    try {
      await api('POST', instanceBase() + '/rename', { path: item.path, name: name });
      toast('已重命名为 ' + name);
      await loadDir(state.dir);
    } catch (error) {
      toast('重命名失败：' + error.message, true);
    }
  }

  async function removeEntry(item) {
    var ok = await confirmBox(
      '删除',
      '确定删除' + (item.dir ? '目录' : '文件') + '「' + item.name + '」？该操作不可恢复。',
      true
    );
    if (!ok) {
      return;
    }
    try {
      await api('DELETE', instanceBase() + '/file?path=' + encodeURIComponent(item.path));
      toast('已删除 ' + item.name);
      if (state.editing === item.path) {
        state.editing = null;
        hide($('files-editor'));
      }
      await loadDir(state.dir);
    } catch (error) {
      toast('删除失败：' + error.message, true);
    }
  }

  async function newFolder() {
    var name = await ask({ title: '新建文件夹', message: '位置：/' + state.dir, input: true, placeholder: '文件夹名称' });
    if (!name) {
      return;
    }
    try {
      await api('POST', instanceBase() + '/mkdir', { path: state.dir, name: name });
      toast('已新建文件夹 ' + name);
      await loadDir(state.dir);
    } catch (error) {
      toast('新建失败：' + error.message, true);
    }
  }

  async function newFile() {
    var name = await ask({ title: '新建文件', message: '位置：/' + state.dir, input: true, placeholder: '例如 server.properties' });
    if (!name) {
      return;
    }
    var relative = state.dir ? state.dir + '/' + name : name;
    try {
      await api('PUT', instanceBase() + '/file?path=' + encodeURIComponent(relative), '', true);
      toast('已新建文件 ' + name);
      await loadDir(state.dir);
      await openFile(relative);
    } catch (error) {
      toast('新建失败：' + error.message, true);
    }
  }

  function uploadFile() {
    var input = $('files-input');
    input.value = '';
    input.click();
  }

  async function handleUpload(event) {
    var file = event.target.files && event.target.files[0];
    if (!file) {
      return;
    }
    try {
      var data = await readAsBase64(file);
      await api('POST', instanceBase() + '/upload', { dir: state.dir, name: file.name, data: data });
      toast('已上传 ' + file.name + '（' + formatSize(file.size) + '）');
      await loadDir(state.dir);
    } catch (error) {
      toast('上传失败：' + error.message, true);
    }
  }

  function readAsBase64(file) {
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onerror = function () {
        reject(new Error('读取本地文件失败'));
      };
      reader.onload = function () {
        var result = String(reader.result || '');
        var comma = result.indexOf(',');
        resolve(comma >= 0 ? result.slice(comma + 1) : result);
      };
      reader.readAsDataURL(file);
    });
  }

  async function copyLan() {
    var url = window.__lanUrl || '';
    if (!url) {
      toast('暂未获取到局域网地址', true);
      return;
    }
    var done = false;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(url);
        done = true;
      }
    } catch (error) {
      done = false;
    }
    if (!done) {
      try {
        var helper = document.createElement('textarea');
        helper.value = url;
        helper.style.position = 'fixed';
        helper.style.opacity = '0';
        document.body.appendChild(helper);
        helper.select();
        done = document.execCommand('copy');
        document.body.removeChild(helper);
      } catch (error) {
        done = false;
      }
    }
    toast(done ? '已复制：' + url : '请手动复制：' + url);
  }

  /* ---------------- 实例设置：端口 + pumpkin.toml 图形化 ---------------- */

  var settings = {
    id: '',
    name: '',
    schema: null,
    values: {},
    originals: {},
    controls: {},
    port: { current: 0, timer: null, valid: true }
  };

  function el(tag, className, text) {
    var node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = text;
    }
    return node;
  }

  function settingsBase() {
    return '/api/instances/' + encodeURIComponent(settings.id);
  }

  async function openSettings(item) {
    settings.id = item.id;
    settings.name = item.name || item.id;
    settings.schema = null;
    settings.values = {};
    settings.originals = {};
    settings.controls = {};
    $('settings-title').textContent = '实例设置 · ' + settings.name;
    $('settings-crumb').textContent = 'pumpkin.toml';
    $('settings-sections').innerHTML = '';
    $('settings-port').innerHTML = '';
    show($('settings'));
    await Promise.all([loadConfig(), loadPort()]);
  }

  async function loadConfig() {
    try {
      var data = await api('GET', settingsBase() + '/config');
      settings.schema = data && data.schema ? data.schema : null;
      settings.values = {};
      settings.originals = {};
      settings.controls = {};
      renderSections();
      $('settings-crumb').textContent = 'pumpkin.toml · 共 '
        + ((settings.schema && settings.schema.total) || 0) + ' 项';
    } catch (error) {
      toast('读取配置失败：' + error.message, true);
    }
  }

  function fieldValue(field) {
    var value = field.value;
    return value === undefined || value === null ? field.default : value;
  }

  function renderSections() {
    var host = $('settings-sections');
    host.innerHTML = '';
    if (!settings.schema || !settings.schema.sections) {
      return;
    }
    settings.schema.sections.forEach(function (section) {
      var box = document.createElement('details');
      box.className = 'settings-section';
      // 端口所在的节默认展开，其余折叠，避免长列表把手机屏撑爆。
      if (section.path === 'networking.java' || section.path === '') {
        box.open = true;
      }
      var summary = document.createElement('summary');
      summary.appendChild(el('span', 'settings-section-name', section.label || section.path));
      summary.appendChild(el('span', 'settings-section-path', section.path || '顶层'));
      box.appendChild(summary);
      if (section.help) {
        box.appendChild(el('p', 'settings-help', section.help));
      }
      (section.fields || []).forEach(function (field) {
        box.appendChild(renderField(field));
      });
      host.appendChild(box);
    });
    renderUnknown();
  }

  function renderField(field) {
    var row = document.createElement('div');
    row.className = 'settings-field';
    row.dataset.key = field.key;

    var head = document.createElement('div');
    head.className = 'settings-field-head';
    head.appendChild(el('span', 'settings-field-label', field.label || field.key));
    if (!field.present) {
      head.appendChild(el('span', 'settings-missing', '文件中缺省'));
    }
    row.appendChild(head);
    row.appendChild(el('div', 'settings-field-key', field.key));
    if (field.help) {
      row.appendChild(el('p', 'settings-help', field.help));
    }

    var value = fieldValue(field);
    settings.values[field.key] = value;
    settings.originals[field.key] = value;

    var control = document.createElement('div');
    control.className = 'settings-control';
    row.appendChild(control);

    var type = field.type;
    if (type === 'bool') {
      var label = el('label', 'switch');
      var box = document.createElement('input');
      box.type = 'checkbox';
      box.checked = !!value;
      box.onchange = function () {
        settings.values[field.key] = box.checked;
      };
      label.appendChild(box);
      label.appendChild(el('span', 'switch-track'));
      control.appendChild(label);
      settings.controls[field.key] = function (next) {
        box.checked = !!next;
      };
    } else if (type === 'enum') {
      var select = document.createElement('select');
      (field.options || []).forEach(function (option) {
        var item = document.createElement('option');
        item.value = option;
        item.textContent = option;
        select.appendChild(item);
      });
      if (select.querySelector('option[value="' + value + '"]')) {
        select.value = value;
      }
      select.onchange = function () {
        settings.values[field.key] = select.value;
      };
      control.appendChild(select);
      settings.controls[field.key] = function (next) {
        select.value = next;
      };
    } else if (type === 'int' || type === 'float') {
      var number = document.createElement('input');
      number.type = 'number';
      number.value = Number(value);
      if (type === 'int') {
        number.step = String(field.step && field.step > 0 ? field.step : 1);
      } else {
        number.step = String(field.step && field.step > 0 ? field.step : 0.1);
      }
      if (field.min !== undefined && field.max && field.max > field.min) {
        number.min = String(field.min);
        number.max = String(field.max);
      }
      number.oninput = function () {
        var parsed = Number(number.value);
        settings.values[field.key] = isNaN(parsed) ? 0 : parsed;
        number.classList.toggle('invalid', isNaN(parsed)
          || (field.min !== undefined && field.max > field.min
            && (parsed < field.min || parsed > field.max)));
      };
      control.appendChild(number);
      if (field.min !== undefined && field.max && field.max > field.min) {
        control.appendChild(el('span', 'settings-range', field.min + ' ~ ' + field.max));
      }
      settings.controls[field.key] = function (next) {
        number.value = Number(next);
        number.classList.remove('invalid');
      };
    } else if (type === 'list') {
      control.appendChild(buildList(field, Array.isArray(value) ? value.slice() : []));
    } else {
      var input = document.createElement('input');
      input.type = 'text';
      input.value = value === null || value === undefined ? '' : String(value);
      input.oninput = function () {
        settings.values[field.key] = input.value;
      };
      control.appendChild(input);
      settings.controls[field.key] = function (next) {
        input.value = next === null || next === undefined ? '' : String(next);
      };
    }
    return row;
  }

  function buildList(field, initial) {
    var wrap = el('div', 'tag-editor');
    var chips = el('div', 'tag-chips');
    wrap.appendChild(chips);
    var current = initial.slice();
    settings.values[field.key] = current.slice();

    function sync() {
      chips.innerHTML = '';
      if (!current.length) {
        chips.appendChild(el('span', 'muted', '(空)'));
      }
      current.forEach(function (item, index) {
        var chip = el('span', 'tag-chip', item);
        var drop = el('button', 'tag-drop', '×');
        drop.type = 'button';
        drop.onclick = function () {
          current.splice(index, 1);
          sync();
        };
        chip.appendChild(drop);
        chips.appendChild(chip);
      });
      settings.values[field.key] = current.slice();
    }

    var adder = el('div', 'tag-adder');
    var input = document.createElement('input');
    input.type = 'text';
    input.placeholder = '输入后点添加';
    var add = el('button', 'ghost', '添加');
    add.type = 'button';
    add.onclick = function () {
      var text = input.value.trim();
      if (!text) {
        return;
      }
      current.push(text);
      input.value = '';
      sync();
    };
    adder.appendChild(input);
    adder.appendChild(add);
    wrap.appendChild(adder);
    settings.controls[field.key] = function (next) {
      current = Array.isArray(next) ? next.slice() : [];
      sync();
    };
    sync();
    return wrap;
  }

  function renderUnknown() {
    var unknown = settings.schema && settings.schema.unknown ? settings.schema.unknown : [];
    if (!unknown.length) {
      return;
    }
    var box = document.createElement('details');
    box.className = 'settings-section settings-unknown';
    var summary = document.createElement('summary');
    summary.appendChild(el('span', 'settings-section-name', '文件中的其它自定义键（只读保留）'));
    summary.appendChild(el('span', 'settings-section-path', unknown.length + ' 项'));
    box.appendChild(summary);
    box.appendChild(el('p', 'settings-help', '以下键不在面板覆盖范围内，保存时会原样保留，不会被改写。'));
    unknown.forEach(function (item) {
      box.appendChild(el('pre', 'settings-raw', '[' + item.section + '] ' + item.key + ' = ' + item.text));
    });
    $('settings-sections').appendChild(box);
  }

  function collectUpdates() {
    var updates = {};
    var count = 0;
    Object.keys(settings.values).forEach(function (key) {
      var now = JSON.stringify(settings.values[key]);
      var old = JSON.stringify(settings.originals[key]);
      if (now !== old) {
        updates[key] = settings.values[key];
        count += 1;
      }
    });
    return { updates: updates, count: count };
  }

  async function saveSettings() {
    var payload = collectUpdates();
    if (!payload.count) {
      toast('没有需要保存的修改');
      return;
    }
    try {
      var result = await api('PUT', settingsBase() + '/config', { updates: payload.updates });
      toast('已保存 ' + payload.count + ' 项配置'
        + (result && result.backup ? '，原文件备份为 ' + result.backup : '')
        + '；重启实例后生效');
      await loadConfig();
    } catch (error) {
      toast('保存失败：' + error.message, true);
    }
  }

  async function resetSettings() {
    if (!settings.schema || !settings.schema.sections) {
      return;
    }
    var ok = await confirmBox('恢复默认值', '把所有配置项填回官方默认值（尚未保存，可点“放弃修改”还原）。', false);
    if (!ok) {
      return;
    }
    settings.schema.sections.forEach(function (section) {
      (section.fields || []).forEach(function (field) {
        var setter = settings.controls[field.key];
        if (setter) {
          setter(parseDefault(field));
        }
        settings.values[field.key] = parseDefault(field);
      });
    });
    toast('已填入默认值，确认后点保存');
  }

  function parseDefault(field) {
    var raw = field.default;
    if (field.type === 'bool') {
      return raw === true || raw === 'true';
    }
    if (field.type === 'int' || field.type === 'float') {
      return Number(raw);
    }
    return raw;
  }

  /* ---- 端口 ---- */

  async function loadPort() {
    var host = $('settings-port');
    try {
      var data = await api('GET', settingsBase() + '/port');
      settings.port.current = data.game_port || 0;
      host.innerHTML = '';

      var card = el('div', 'port-card');
      var head = el('div', 'port-head');
      head.appendChild(el('strong', '', '游戏端口'));
      head.appendChild(el('span', 'muted', 'networking.java.address'));
      card.appendChild(head);

      var row = el('div', 'port-row');
      var input = document.createElement('input');
      input.type = 'number';
      input.id = 'port-input';
      input.min = '1';
      input.max = '65535';
      input.value = String(settings.port.current);
      var randomButton = el('button', 'ghost', '随机');
      randomButton.type = 'button';
      var applyButton = el('button', 'primary', '应用端口');
      applyButton.type = 'button';
      row.appendChild(input);
      row.appendChild(randomButton);
      row.appendChild(applyButton);
      card.appendChild(row);

      var hint = el('div', 'port-hint', '');
      hint.id = 'port-hint';
      card.appendChild(hint);

      var extra = el('div', 'muted port-extra',
        '关联端口 · query ' + (data.query_port || '-')
        + ' · management ' + (data.management_port || '-')
        + ' · bedrock ' + (data.bedrock_port || '-')
        + ' · 面板 ' + (data.panel_port || '-'));
      card.appendChild(extra);
      host.appendChild(card);

      function setHint(ok, message) {
        settings.port.valid = ok;
        hint.textContent = message;
        hint.className = 'port-hint' + (ok ? ' ok' : ' error');
        applyButton.disabled = !ok || Number(input.value) === settings.port.current;
        applyButton.classList.toggle('disabled', applyButton.disabled);
      }

      function validateNow() {
        var port = Number(input.value);
        if (!port || port < 1 || port > 65535) {
          setHint(false, '端口必须在 1-65535 之间');
          return;
        }
        if (port === settings.port.current) {
          setHint(true, '当前端口，无需修改');
          return;
        }
        api('GET', settingsBase() + '/port/check?port=' + port).then(function (result) {
          if (result && result.ok) {
            setHint(true, '端口 ' + port + ' 可用，保存后需重启实例生效');
          } else {
            setHint(false, (result && result.reason) || '端口不可用');
          }
        }).catch(function (error) {
          setHint(false, error.message);
        });
      }

      input.oninput = function () {
        window.clearTimeout(settings.port.timer);
        settings.port.timer = window.setTimeout(validateNow, 350);
      };

      randomButton.onclick = async function () {
        try {
          var picked = await api('POST', settingsBase() + '/port/random');
          input.value = String(picked.port);
          validateNow();
        } catch (error) {
          toast('随机端口失败：' + error.message, true);
        }
      };

      applyButton.onclick = async function () {
        var port = Number(input.value);
        try {
          await api('PUT', settingsBase() + '/port', { port: port });
          settings.port.current = port;
          toast('游戏端口已改为 ' + port + '，需重启实例生效');
          var restart = await confirmBox(
            '需要重启',
            '端口修改只写入配置，正在运行的进程仍监听旧端口。是否立即重启实例？',
            false
          );
          if (restart) {
            await act(settings.id, 'restart');
          }
          await loadPort();
          await loadStatus();
        } catch (error) {
          toast('修改端口失败：' + error.message, true);
        }
      };

      setHint(true, '当前端口 ' + settings.port.current + (data.running ? '（实例运行中）' : ''));
      applyButton.disabled = true;
    } catch (error) {
      host.innerHTML = '';
      host.appendChild(el('div', 'port-hint error', '读取端口失败：' + error.message));
    }
  }

  /* ---------------- 启动 ---------------- */

  function bind() {
    $('theme-toggle').onclick = cycleTheme;

    $('console-close').onclick = closeConsole;
    $('console-clear').onclick = clearConsole;
    $('console-send').onclick = sendConsoleCommand;
    $('console-autoscroll').onclick = function (event) {
      toggleConsoleScroll(event.currentTarget);
    };
    $('console-command').onkeydown = function (event) {
      if (event.key === 'Enter') {
        event.preventDefault();
        sendConsoleCommand();
      }
    };

    $('refresh').onclick = function () {
      loadStatus();
      loadNet();
    };
    $('copy-lan').onclick = copyLan;
    $('toggle-create').onclick = function () {
      var body = $('create-body');
      if (body.classList.contains('hidden')) {
        show(body);
        // 展开时若端口为空，直接摇一个未占用端口，实现「默认随机」。
        if (!$('new-port').value.trim()) {
          randomNewPort();
        }
      } else {
        hide(body);
      }
    };
    $('create').onclick = createInstance;
    $('new-port-random').onclick = randomNewPort;
    $('new-port').oninput = function () {
      window.clearTimeout(checkNewPort.timer);
      checkNewPort.timer = window.setTimeout(checkNewPort, 350);
    };

    $('settings-close').onclick = function () {
      hide($('settings'));
    };
    $('settings-save').onclick = saveSettings;
    $('settings-reset').onclick = resetSettings;
    $('settings-discard').onclick = function () {
      loadConfig().catch(function (error) {
        toast(error.message, true);
      });
    };

    $('files-close').onclick = function () {
      hide($('files'));
    };
    $('files-refresh').onclick = function () {
      loadDir(state.dir).catch(function (error) {
        toast(error.message, true);
      });
    };
    $('files-mkdir').onclick = newFolder;
    $('files-newfile').onclick = newFile;
    $('files-upload').onclick = uploadFile;
    $('files-input').onchange = handleUpload;
    $('editor-save').onclick = saveFile;
    $('editor-close').onclick = function () {
      state.editing = null;
      hide($('files-editor'));
    };
    $('editor-delete').onclick = function () {
      if (!state.editing) {
        return;
      }
      removeEntry({ name: state.editing, path: state.editing, dir: false });
    };
    $('editor-rename').onclick = function () {
      if (!state.editing) {
        return;
      }
      var parts = state.editing.split('/');
      var name = parts.pop();
      renameEntry({ name: name, path: state.editing });
    };
  }

  function start() {
    initTheme();
    bind();
    initLan();
    loadStatus();
    loadNet();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
  } else {
    start();
  }
})();
