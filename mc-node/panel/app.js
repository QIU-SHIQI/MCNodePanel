//! MC Node 面板前端：实例管理 + 日志 + 文件管理。
//! 关键点：全部交互用自绘弹窗实现，不依赖 WebView 里常被吞掉的 confirm/prompt。

(function () {
  'use strict';

  var state = {
    status: null,
    filesId: '',
    filesName: '',
    dir: '',
    editing: null,
    // 0.4.1：文件管理多选（path -> true），切换目录时清空。
    selected: {},
    // 0.2.8：引擎清单（/api/engines）与 Fabric 版本缓存。
    engines: null,
    fabricGames: null,
    fabricIndex: {},
    fabricLoaded: false
  };

  // 0.9.0：实例列表签名，避免每次轮询都整表重绘。
  var statusSignature = null;

  function $(id) {
    return document.getElementById(id);
  }

  // 1.0.1：API Key 只存在本机（浏览器 localStorage / App 内 WebView），节点侧存 node.toml。
  var API_KEY_STORE = 'mcnode_api_key';
  function getApiKey() {
    try {
      var stored = window.localStorage.getItem(API_KEY_STORE) || '';
      if (stored) { return stored; }
      // App 内 WebView 首次加载时把密钥放在 URL 里带进来，随后写入 localStorage。
      var fromUrl = new URLSearchParams(window.location.search).get('api_key') || '';
      if (fromUrl) { setApiKey(fromUrl); }
      return fromUrl;
    } catch (error) { return ''; }
  }
  function setApiKey(value) {
    try {
      if (value) { window.localStorage.setItem(API_KEY_STORE, value); }
      else { window.localStorage.removeItem(API_KEY_STORE); }
    } catch (error) { /* 隐私模式下忽略，用户仍可手动输入密钥 */ }
  }

  // 1.0.5：锁定状态只存本机，锁定后禁止生成 / 清除，防止误触或他人改动。
  var API_KEY_LOCK_STORE = 'mcnode_api_key_locked';
  function isApiKeyLocked() {
    try { return window.localStorage.getItem(API_KEY_LOCK_STORE) === '1'; }
    catch (error) { return false; }
  }
  function setApiKeyLocked(locked) {
    try { window.localStorage.setItem(API_KEY_LOCK_STORE, locked ? '1' : '0'); }
    catch (error) { /* 隐私模式忽略 */ }
    syncApiKeyLockUi();
  }
  function syncApiKeyLockUi() {
    var locked = isApiKeyLocked();
    var generate = $('app-settings-apikey-generate');
    var clear = $('app-settings-apikey-clear');
    var input = $('app-settings-apikey');
    var button = $('app-settings-apikey-lock');
    var hint = $('app-settings-apikey-lock-hint');
    if (generate) generate.disabled = locked;
    if (clear) clear.disabled = locked;
    if (input) input.disabled = locked;
    if (button) button.textContent = locked ? '🔒 锁定中（点此解锁）' : '🔓 解锁';
    if (hint) hint.textContent = locked
      ? '已锁定：生成 / 清除已禁用，点「锁定中」解锁后可改动。'
      : '已解锁：可生成 / 清除。点「解锁」按钮可锁定。';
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
    var options = { method: method, headers: { 'X-MCNode-UI': '1' } };
    var savedKey = getApiKey();
    if (savedKey) {
      options.headers['X-API-Key'] = savedKey;
    }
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
      if (response.status === 401) {
        message = 'API Key 无效或缺失：' + message;
      }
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
      cancelButton.textContent = options.cancelText || '取消';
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

  /** 停止实例统一走「强行停止」确认，避免误触踢掉在线玩家。 */
  function confirmStop(name) {
    return ask({
      title: '强行停止',
      message: '确定强行停止「' + name + '」？服务端会先收到 stop 指令，超时未退出将被强制结束进程，未保存的世界进度可能丢失。',
      danger: true,
      confirmText: '强行停止'
    });
  }

  /* ---------------- 自定义背景（颜色 + 透明度） ---------------- */

  var CUSTOM_THEME_KEY = 'mcnode-custom-theme';

  function hexToRgba(hex, alpha) {
    var clean = String(hex || '').replace('#', '');
    if (clean.length === 3) {
      clean = clean[0] + clean[0] + clean[1] + clean[1] + clean[2] + clean[2];
    }
    if (clean.length !== 6) {
      return null;
    }
    var r = parseInt(clean.slice(0, 2), 16);
    var g = parseInt(clean.slice(2, 4), 16);
    var b = parseInt(clean.slice(4, 6), 16);
    return 'rgba(' + r + ',' + g + ',' + b + ',' + (alpha == null ? 1 : alpha) + ')';
  }

  function customTheme() {
    try {
      return JSON.parse(window.localStorage.getItem(CUSTOM_THEME_KEY) || 'null');
    } catch (error) {
      return null;
    }
  }

  function applyCustomTheme() {
    var theme = customTheme();
    var root = document.documentElement;
    if (!theme) {
      root.style.removeProperty('--bg');
      root.style.removeProperty('--panel');
      return;
    }
    if (theme.panel) {
      root.style.setProperty('--bg', hexToRgba(theme.panel, theme.panelAlpha == null ? 1 : theme.panelAlpha));
    }
    if (theme.card) {
      root.style.setProperty('--panel', hexToRgba(theme.card, theme.cardAlpha == null ? 1 : theme.cardAlpha));
    }
  }

  function syncThemeControls() {
    var theme = customTheme() || {};
    var dark = document.documentElement.getAttribute('data-theme') !== 'light';
    var panelColor = $('theme-panel-color');
    if (!panelColor) {
      return;
    }
    panelColor.value = theme.panel || (dark ? '#10141a' : '#f4f8fd');
    $('theme-card-color').value = theme.card || (dark ? '#171d26' : '#ffffff');
    var panelAlpha = Math.round((theme.panelAlpha == null ? 1 : theme.panelAlpha) * 100);
    var cardAlpha = Math.round((theme.cardAlpha == null ? 1 : theme.cardAlpha) * 100);
    $('theme-panel-alpha').value = String(panelAlpha);
    $('theme-card-alpha').value = String(cardAlpha);
    $('theme-panel-alpha-label').textContent = panelAlpha + '%';
    $('theme-card-alpha-label').textContent = cardAlpha + '%';
  }

  function saveCustomTheme() {
    var theme = {
      panel: $('theme-panel-color').value,
      panelAlpha: Number($('theme-panel-alpha').value) / 100,
      card: $('theme-card-color').value,
      cardAlpha: Number($('theme-card-alpha').value) / 100
    };
    try {
      window.localStorage.setItem(CUSTOM_THEME_KEY, JSON.stringify(theme));
    } catch (error) { /* 隐私模式下忽略 */ }
    applyCustomTheme();
    syncThemeControls();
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

  function refreshTunnelBrief() {
    api('GET', '/api/tunnel').then(function (data) {
      var label = !data || !data.has_token
        ? '未登录'
        : (data.running ? '运行中' : '未运行');
      if (label !== state.tunnelLabel) {
        state.tunnelLabel = label;
        if (state.status) {
          renderStatus(state.status);
        }
      }
    }).catch(function () { });
  }

  function runServerAction(item, action, source) {
    if (source) { source.classList.add('busy'); }
    api('POST', '/api/instances/' + encodeURIComponent(item.id) + '/' + action)
      .then(function () {
        toast('正在' + (ACTION_LABELS[action] || action));
        loadStatus();
      })
      .catch(function (error) {
        toast('操作失败：' + error.message, true);
      })
      .then(function () {
        if (source) { source.classList.remove('busy'); }
      });
  }

  /** 0.9.6：实例状态以后端 phase 为准；running 只作兼容回退。 */
  function isInstanceRunning(item) {
    return !!item && (item.phase === 'running' || item.running === true);
  }

  function simpleServerCard(item) {
    var row = el('div', 'server-row');
    row.dataset.phase = isInstanceRunning(item) ? 'running' : 'stopped';
    row.onclick = function () {
      hideAllDrawers(null);
      openConsole(item);
    };
    var main = el('div', 'server-row-main');
    var title = el('div', 'server-row-title');
    title.appendChild(el('strong', '', item.name || item.id));
    title.appendChild(el('span', 'server-pill' + (isInstanceRunning(item) ? ' on' : ''),
      isInstanceRunning(item) ? '运行中' : '已停止'));
    main.appendChild(title);
    main.appendChild(el('div', 'server-row-meta',
      (item.engine === 'fabric' ? 'Fabric' : (item.engine || 'Horizon'))
      + (item.game_version ? ' ' + item.game_version : '')
      + ' · 端口 ' + (item.game_port || '-')));
    row.appendChild(main);

    // 0.9.7：首页简洁列表也能直接启停，不用先进详情。
    var actions = el('div', 'server-row-actions');
    [['启动', 'start'], ['停止', 'stop'], ['重启', 'restart']].forEach(function (pair) {
      var button = document.createElement('button');
      button.type = 'button';
      button.className = 'act act-' + pair[1];
      button.textContent = pair[0];
      // 颜色固定按动作语义，可用性跟服务器状态走。
      button.disabled = pair[1] === 'start' ? isInstanceRunning(item) : !isInstanceRunning(item);
      button.onclick = function (event) {
        event.stopPropagation();
        if (pair[1] === 'stop') {
          confirmStop(item.name || item.id).then(function (ok) {
            if (ok) { runServerAction(item, pair[1], button); }
          });
          return;
        }
        runServerAction(item, pair[1], button);
      };
      actions.appendChild(button);
    });
    var manage = document.createElement('button');
    manage.type = 'button';
    manage.className = 'ghost';
    manage.textContent = '管理';
    manage.onclick = function (event) {
      event.stopPropagation();
      hideAllDrawers(null);
      openConsole(item);
    };
    actions.appendChild(manage);
    var remove = document.createElement('button');
    remove.type = 'button';
    remove.className = 'ghost danger';
    remove.textContent = '删除';
    remove.onclick = function (event) {
      event.stopPropagation();
      removeInstance(item);
    };
    actions.appendChild(remove);
    row.appendChild(actions);
    return row;
  }

  function renderStatus(status) {
    state.status = status || {};
    $('version').textContent = 'v' + (state.status.version || '-');

    var stats = $('overview');
    stats.innerHTML = '';
    stats.appendChild(statCard('实例总数', state.status.total || 0));
    stats.appendChild(statCard('运行中', state.status.running || 0));
    // 0.9.6：首页直接显示樱花内网穿透状态，不用再点进设置看。
    stats.appendChild(statCard('内网穿透', state.tunnelLabel || '读取中'));
    var items = state.status.instances || [];
    var list = $('instances');
    var full = $('servers-list');
    $('instances-count').textContent = items.length + ' 个实例';
    if ($('servers-count')) {
      $('servers-count').textContent = items.length + ' 个实例';
    }

    // 0.9.0：状态轮询每 3 秒一次，数据没变就不重建整棵实例 DOM，
    // 否则内联控制台会被反复销毁/重建，切换页面明显卡顿。
    var signature = items.map(function (item) {
      return [item.id, item.name, item.phase, item.game_port, item.api_port].join('|');
    }).join(',');
    if (signature === statusSignature && list.childElementCount > 0) {
      return;
    }
    statusSignature = signature;
    list.innerHTML = '';
    if (full) {
      full.innerHTML = '';
    }

    if (!items.length) {
      var empty = document.createElement('p');
      empty.className = 'empty';
      empty.textContent = '还没有实例，去「服务器」页新建一个。';
      list.appendChild(empty);
      if (full) {
        var emptyFull = empty.cloneNode(true);
        emptyFull.textContent = '还没有实例，点右上角「+ 新建服务器」创建一个。';
        full.appendChild(emptyFull);
      }
      return;
    }
    items.forEach(function (item) {
      list.appendChild(simpleServerCard(item));
      if (full) {
        full.appendChild(instanceCard(item));
      }
    });
    inlineWatch = [];
    startInlinePolling();
  }

  function instanceCard(item) {
    var card = document.createElement('div');
    card.className = 'instance';
    card.dataset.phase = isInstanceRunning(item) ? 'running' : 'stopped';

    var head = document.createElement('div');
    head.className = 'instance-head';

    var name = document.createElement('strong');
    name.className = 'instance-name';
    name.textContent = item.name || item.id;
    head.appendChild(name);

    var phase = document.createElement('span');
    phase.className = 'pill ' + (isInstanceRunning(item) ? 'running' : 'stopped');
    phase.textContent = isInstanceRunning(item) ? '运行中' : '已停止';
    head.appendChild(phase);

    head.style.cursor = 'pointer';
    head.title = '点击进入服务器详情';
    head.onclick = function () { openConsole(item); };
    card.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'instance-meta';
    meta.textContent = 'ID ' + item.id
      + ' · ' + engineLabel(item)
      + ' · 游戏端口 ' + (item.game_port === undefined ? '-' : item.game_port)
      + ' · API 端口 ' + (item.api_port === undefined ? '-' : item.api_port);
    card.appendChild(meta);

    // 0.7.6：内容直接常驻铺开，顶部快捷按钮与「打开完整…」链接都去掉。
    // 0.7.2：控制台与玩家常驻铺开，不再收起。
    buildInline(item, card);

    var actions = document.createElement('div');
    actions.className = 'instance-actions';

    // 0.5.1 重排：十几个按钮不再平铺成一整片，按功能分三组。
    function actionGroup(label, buttons, danger) {
      var wrap = document.createElement('div');
      wrap.className = 'action-group' + (danger ? ' danger' : '');
      wrap.appendChild(el('span', 'action-group-label', label));
      var row = document.createElement('div');
      row.className = 'action-group-row';
      buttons.forEach(function (spec) {
        var btn = actionButton(row, spec[0], spec[1], spec[2]);
        if (spec[3]) {
          btn.disabled = spec[3] === 'start' ? isInstanceRunning(item) : !isInstanceRunning(item);
        }
      });
      wrap.appendChild(row);
      actions.appendChild(wrap);
    }

    actionGroup('运行控制', [
      ['启动', 'act act-start', function (btn) { act(item.id, 'start', btn); }, 'start'],
      ['停止', 'act act-stop', function (btn) {
        confirmStop(item.name || item.id).then(function (ok) {
          if (ok) { act(item.id, 'stop', btn); }
        });
      }, 'stop'],
      ['重启', 'act act-restart', function (btn) { act(item.id, 'restart', btn); }, 'restart'],
      ['日志', 'ghost', function () { showLogs(item); }]
    ]);

    var manage = [
      ['文件', 'primary', function () { openFiles(item); }],
      ['设置', 'primary', function () { openSettings(item); }],
      ['备份', 'primary', function () { openBackups(item); }],
      ['白名单', 'ghost', function () { openWhitelist(item); }],
      ['Mods', 'ghost', function () { openMods(item); }],
      ['快捷指令', 'ghost', function () { openShortcuts(item); }]
    ];
    if (item.engine === 'fabric') {
      manage.splice(1, 0,
        ['在线搭建', 'primary', function () { openSetup(item); }],
        ['启动文件', 'ghost', function () { openLaunch(item); }]);
    }
    actionGroup('管理与文件', manage);
    actionGroup('危险操作', [
      ['删除', 'danger', function () { removeInstance(item); }]
    ], true);

    card.appendChild(actions);
    return card;
  }

  /* ---------------- 0.7.2：实例卡片内常驻展示控制台 / 玩家 ---------------- */

  var INLINE_MAX_CHARS = 60000; // 控制台超过 6 万字符自动只保留最新部分
  var inlineCache = {};      // id -> { seq, text }，卡片重绘时保住日志游标
  var inlineWatch = [];      // 当前页面上的所有实例
  var inlineTimer = null;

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

  function buildInline(item, card) {
    var cached = inlineCache[item.id] || { seq: 0, text: '' };
    var box = el('div', 'instance-inline');
    box.dataset.id = item.id;

    var consoleHead = el('div', 'inline-section-head');
    consoleHead.appendChild(el('span', '', '控制台 · 实时'));
    var clearButton = el('button', 'inline-clear', '清理');
    clearButton.type = 'button';
    clearButton.title = '清空这台实例的控制台日志';
    clearButton.onclick = function () { clearInlineConsole(item.id); };
    consoleHead.appendChild(clearButton);
    box.appendChild(consoleHead);
    var pre = el('pre', 'inline-console mono', cached.text || '连接中…');
    box.appendChild(pre);

    var row = el('div', 'inline-cmd-row');
    var input = document.createElement('input');
    input.type = 'text';
    input.placeholder = '输入命令，回车发送';
    var send = el('button', 'ghost', '发送');
    send.type = 'button';
    var sendCmd = async function () {
      var text = input.value.trim();
      if (!text) {
        return;
      }
      input.value = '';
      try {
        await api('POST', '/api/instances/' + encodeURIComponent(item.id)
          + '/console', { line: text });
        pollInlineOne(item.id);
      } catch (error) {
        toast(error.message, true);
      }
    };
    input.onkeydown = function (event) {
      if (event.key === 'Enter') {
        sendCmd();
      }
    };
    send.onclick = sendCmd;
    row.appendChild(input);
    row.appendChild(send);
    box.appendChild(row);

    var playersBox = el('div', 'inline-players');
    playersBox.appendChild(el('div', 'muted', '玩家读取中…'));
    box.appendChild(el('div', 'inline-section-head', '玩家 · 在线与统计'));
    box.appendChild(playersBox);

    card.appendChild(box);
    inlineWatch.push({ id: item.id, seq: cached.seq, pre: pre, players: playersBox });
    // 立刻拉一次，不依赖定时器第一次 tick；避免长时间停在「连接中…」。
    pollInlineOne(item.id);
  }

  async function clearInlineConsole(id) {
    try {
      await api('POST', '/api/instances/' + encodeURIComponent(id)
        + '/console/clear', {});
    } catch (error) {
      toast(error.message, true);
      return;
    }
    for (var i = 0; i < inlineWatch.length; i++) {
      if (inlineWatch[i].id !== id) {
        continue;
      }
      inlineWatch[i].seq = 0;
      inlineWatch[i].pre.textContent = '（控制台已清空）';
      inlineCache[id] = { seq: 0, text: '' };
      toast('控制台已清空');
      return;
    }
  }

  function focusInline(item, kind) {
    var cards = document.querySelectorAll('.instance');
    for (var i = 0; i < cards.length; i++) {
      var box = cards[i].querySelector('.instance-inline');
      if (!box || box.dataset.id !== item.id) {
        continue;
      }
      var target = kind === 'console'
        ? box.querySelector('.inline-console')
        : box.querySelector('.inline-players');
      if (target) {
        target.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }
      return;
    }
  }

  function startInlinePolling() {
    if (inlineTimer) {
      window.clearInterval(inlineTimer);
    }
    inlineTimer = window.setInterval(pollInlineAll, 2000);
    pollInlineAll();
  }

  async function pollInlineAll() {
    for (var i = 0; i < inlineWatch.length; i++) {
      pollInlineOne(inlineWatch[i].id);
    }
  }

  async function pollInlineOne(id) {
    var watch = null;
    for (var i = 0; i < inlineWatch.length; i++) {
      if (inlineWatch[i].id === id) {
        watch = inlineWatch[i];
        break;
      }
    }
    if (!watch) {
      return;
    }
    var base = '/api/instances/' + encodeURIComponent(id);
    try {
      var data = await api('GET', base + '/console?since=' + watch.seq + '&limit=800');
      var lines = data.lines || [];
      if (!lines.length && watch.pre.textContent.indexOf('连接中') >= 0) {
        watch.pre.textContent = '（服务端暂无日志输出，等待中…）';
      }
      lines.forEach(function (row) {
        if (row.text) {
          var base = watch.pre.textContent;
          watch.pre.textContent = (base.indexOf('连接中') >= 0 || base.indexOf('暂无日志') >= 0
            ? '' : base + '\n') + row.text;
        }
        if (row.seq) {
          watch.seq = row.seq;
        }
      });
      if (watch.pre.textContent.length > INLINE_MAX_CHARS) {
        watch.pre.textContent = watch.pre.textContent.slice(-INLINE_MAX_CHARS);
      }
      watch.pre.scrollTop = watch.pre.scrollHeight;
      inlineCache[id] = { seq: watch.seq, text: watch.pre.textContent };
    } catch (error) {
      watch.pre.textContent = '读取失败：' + error.message;
    }
    try {
      var players = await api('GET', base + '/players');
      var online = players.online || [];
      watch.players.innerHTML = '';
      watch.players.appendChild(el('div', 'inline-head',
        '在线 ' + (Number(players.online_count) || 0)
        + (Number(players.max_players) ? ' / ' + players.max_players : '')
        + (online.length ? ' · ' + online.join('、') : ' · 暂无玩家在线')));
      var rows = players.players || [];
      if (!rows.length) {
        watch.players.appendChild(el('div', 'muted', '存档里还没有统计数据。'));
      }
      rows.forEach(function (row) {
        var line = el('div', 'inline-player-row');
        line.appendChild(el('strong', '',
          (row.name || '玩家') + (row.online ? ' ●' : '')));
        line.appendChild(el('span', '',
          '时长 ' + (row.play_text || '—')
          + ' · 死亡 ' + (Number(row.deaths) || 0)
          + ' · 击杀 ' + (Number(row.mob_kills) || 0)
          + ' · 挖掘 ' + (Number(row.mined) || 0)
          + ' · ' + (Number(row.distance_km) || 0) + ' km'));
        watch.players.appendChild(line);
      });
    } catch (error) {
      watch.players.textContent = '玩家读取失败：' + error.message;
    }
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

  /* ---------------- 0.5.3：手机资源实时监测 ---------------- */

  var metricsTimer = null;
  var metricsFailures = 0;

  function fmtBytes(value) {
    if (!value || value <= 0) {
      return '0 B';
    }
    var units = ['B', 'KB', 'MB', 'GB', 'TB'];
    var index = 0;
    var size = value;
    while (size >= 1024 && index < units.length - 1) {
      size /= 1024;
      index++;
    }
    return (index === 0 ? String(size) : size.toFixed(1)) + ' ' + units[index];
  }

  async function loadMetrics() {
    var section = $('metrics');
    try {
      var data = await api('GET', '/api/metrics');
      metricsFailures = 0;
      show(section);
    } catch (error) {
      metricsFailures++;
      if (metricsFailures >= 3) {
        hide(section);
        if (metricsTimer) {
          window.clearInterval(metricsTimer);
          metricsTimer = null;
        }
      }
      return;
    }
    var cpu = data.cpu || {};
    var cpuBar = $('metrics-cpu-bar');
    var cores = Number(cpu.cores) || 0;
    var cpuSource = cpu.source || 'stat';
    var cpuLabel = 'CPU 占用' + (cores > 0 ? '（' + cores + ' 核' : '（');
    // /proc/stat 被 ROM 拦掉时后端会给负载估算值，标签必须写清楚来源
    var sourceLabels = {
      loadavg: '负载估算', procs: '进程合计估算', system: '系统接口',
      app: 'App 进程', pressure: 'CPU 压力'
    };
    cpuLabel += sourceLabels[cpuSource] ? (' · ' + sourceLabels[cpuSource] + '）') : '）';
    $('metrics-cpu-label').textContent = cpuLabel;
    var cpuNote = cpu.note ? (' · ' + cpu.note) : '';
    if (cpuSource === 'none') {
      cpuBar.style.width = '0%';
      cpuBar.classList.remove('hot');
      $('metrics-cpu-text').textContent = '读取失败' + (cpu.error ? '：' + cpu.error : '') + cpuNote;
    } else if (cpu.ready === false) {
      cpuBar.style.width = '0%';
      cpuBar.classList.remove('hot');
      $('metrics-cpu-text').textContent = '测量中…' + cpuNote;
    } else {
      var cpuPercent = Number(cpu.percent) || 0;
      cpuBar.style.width = Math.max(0, Math.min(100, cpuPercent)) + '%';
      cpuBar.classList.toggle('hot', cpuPercent >= 85);
      $('metrics-cpu-text').textContent = (cpuSource === 'stat' ? '' : '≈') + cpuPercent + '%（节点 '
        + (Number(cpu.node_percent) || 0).toFixed(1) + '% · 服务端 '
        + (Number(cpu.java_percent) || 0).toFixed(1) + '%）' + cpuNote;
    }

    var ram = data.ram || {};
    var percent = Number(ram.percent) || 0;
    var bar = $('metrics-ram-bar');
    bar.style.width = Math.max(0, Math.min(100, percent)) + '%';
    bar.classList.toggle('hot', percent >= 85);
    $('metrics-ram-text').textContent = fmtBytes(ram.used) + ' / ' + fmtBytes(ram.total)
      + '（' + percent + '%）';

    var storage = (data.storage || [])[0];
    if (storage) {
      $('metrics-disk-label').textContent = '存储空间（' + (storage.label || '节点数据') + '）';
      var diskPercent = Number(storage.percent) || 0;
      var diskBar = $('metrics-disk-bar');
      diskBar.style.width = Math.max(0, Math.min(100, diskPercent)) + '%';
      diskBar.classList.toggle('hot', diskPercent >= 90);
      $('metrics-disk-text').textContent = fmtBytes(storage.used) + ' / ' + fmtBytes(storage.total)
        + '，剩 ' + fmtBytes(storage.available) + '（' + diskPercent + '%）';
    }

    var proc = data.process || {};
    var javaCount = (proc.java || []).length;
    $('metrics-proc').textContent = '节点进程 ' + fmtBytes(proc.node_rss)
      + ' · Java/服务端进程 ' + fmtBytes(proc.java_total_rss)
      + '（' + javaCount + ' 个）';
  }

  /* ---------------- 0.5.3：创建实例的存放路径 ---------------- */

  function selectedStorageDir() {
    var select = $('new-storage');
    if (!select) {
      return '';
    }
    if (select.value === 'shared') {
      return '/storage/emulated/0/MCNode';
    }
    if (select.value === 'external') {
      return (state.storageRoots && state.storageRoots.external) || '';
    }
    if (select.value === 'custom') {
      return $('new-storage-custom').value.trim();
    }
    return '';
  }

  async function loadStorageRoots() {
    try {
      state.storageRoots = await api('GET', '/api/storage-roots');
      var select = $('new-storage');
      var external = $('new-storage').options && state.storageRoots.external;
      for (var i = 0; i < select.options.length; i++) {
        if (select.options[i].value === 'external') {
          select.options[i].disabled = !external;
          if (!external && select.value === 'external') {
            select.value = 'default';
          }
        }
      }
    } catch (error) {
      state.storageRoots = {};
    }
  }

  function refreshStorageHint() {
    var hint = $('new-storage-hint');
    if (!hint) {
      return;
    }
    var customRow = $('new-storage-custom-row');
    var mode = $('new-storage').value;
    if (customRow) {
      if (mode === 'custom') {
        show(customRow);
      } else {
        hide(customRow);
      }
    }
    var labels = {
      default: '实例文件将放在节点数据目录下的 <实例ID>/ 子目录（应用私有目录，最稳妥）。',
      external: '实例文件将放在应用外部私有目录（卸载应用后可保留，需系统支持）。',
      shared: '实例文件将放在手机共享存储 /storage/emulated/0/MCNode/<实例ID>/，可用任何文件管理器直接查看。',
      custom: '填写父目录后，实例文件会创建在 <父目录>/<实例ID>/；路径必须在节点目录、应用外部目录或手机共享存储内。'
    };
    hint.textContent = labels[mode] || labels.default;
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

  var ACTION_LABELS = { start: '启动', stop: '停止', restart: '重启' };

  async function act(id, action, source) {
    // 只让被点的那颗按钮进入「执行中」，同页其它实例的按钮不受影响。
    var buttons = source ? [source] : Array.prototype.slice.call(document.querySelectorAll('.act-' + action));
    buttons.forEach(function (btn) { btn.classList.add('busy'); });
    try {
      await api('POST', '/api/instances/' + encodeURIComponent(id) + '/' + action);
      toast('正在' + (ACTION_LABELS[action] || action));
      await loadStatus();
    } catch (error) {
      toast(error.message, true);
    } finally {
      buttons.forEach(function (btn) { btn.classList.remove('busy'); });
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

  /* ---------------- 0.8.7：模组下载 ---------------- */
  // Modrinth 搜索 + 版本选择；下载前必须明确选择实例与实例内的目标目录。

  var mdState = { project: '', title: '' };
  var dlState = { browsePath: '', target: null };

  function openModDownload() {
    $('md-crumb').textContent = 'Modrinth · 下载前选择位置';
    fillNote($('md-note'), '从 Modrinth 搜索服务端模组。CurseForge 需要个人 API Key，面板不内置；'
      + '下载时可以选目标实例，也能浏览实例内的目录，文件只会写进所选目录。');
    show($('moddownload'));
    if (!$('md-query').value.trim()) {
      searchMods('server optimization');
    }
  }

  function closeModDownload() {
    hide($('moddownload'));
    hide($('dl-modal'));
  }

  async function searchMods(query) {
    var text = (query === undefined ? $('md-query').value : query).trim();
    $('md-query').value = text;
    var host = $('md-results');
    host.textContent = '正在搜索…';
    try {
      var path = '/api/mod-download/search?query=' + encodeURIComponent(text)
        + '&loader=' + encodeURIComponent($('md-loader').value)
        + '&version=' + encodeURIComponent($('md-version').value.trim());
      var data = await api('GET', path);
      renderModResults(data);
    } catch (error) {
      host.textContent = '搜索失败：' + error.message;
    }
  }

  var MOD_LOADERS = {
    fabric: 'Fabric', forge: 'Forge', neoforge: 'NeoForge',
    quilt: 'Quilt', liteloader: 'LiteLoader', rift: 'Rift'
  };

  function compactNum(value) {
    var n = Number(value) || 0;
    if (n >= 1e8) return (n / 1e8).toFixed(2).replace(/\.?0+$/, '') + '亿';
    if (n >= 1e4) return (n / 1e4).toFixed(2).replace(/\.?0+$/, '') + '万';
    return n.toLocaleString();
  }

  function timeAgo(iso) {
    var stamp = Date.parse(iso || '');
    if (!stamp) return '';
    var diff = Math.max(0, (Date.now() - stamp) / 1000);
    if (diff < 3600) return Math.max(1, Math.round(diff / 60)) + ' 分钟前';
    if (diff < 86400) return Math.round(diff / 3600) + ' 小时前';
    if (diff < 86400 * 30) return Math.round(diff / 86400) + ' 天前';
    if (diff < 86400 * 365) return Math.round(diff / (86400 * 30)) + ' 个月前';
    return Math.round(diff / (86400 * 365)) + ' 年前';
  }

  function modEnvLabel(entry) {
    var client = entry.client_side || '';
    var server = entry.server_side || '';
    var hasClient = client && client !== 'unsupported';
    var hasServer = server && server !== 'unsupported';
    if (hasClient && hasServer) return 'Client or server';
    if (hasClient) return 'Client';
    if (hasServer) return 'Server';
    return '';
  }

  function renderModResults(data) {
    var host = $('md-results');
    host.innerHTML = '';
    var mods = (data && data.mods) || [];
    $('md-crumb').textContent = 'Modrinth · ' + mods.length + ' 个结果';
    if (!mods.length) {
      host.textContent = '没有找到匹配的模组，试试英文关键词或切换加载器。';
      return;
    }
    mods.forEach(function (entry) {
      var card = el('div', 'mod-card');

      var icon = document.createElement('img');
      icon.className = 'mod-icon';
      icon.alt = '';
      icon.loading = 'lazy';
      if (entry.icon_url) {
        icon.src = entry.icon_url;
        icon.onerror = function () { this.style.visibility = 'hidden'; };
      } else {
        icon.style.visibility = 'hidden';
      }
      card.appendChild(icon);

      var main = el('div', 'mod-main');
      var name = el('div', 'mod-name');
      name.appendChild(el('strong', '', entry.title || entry.id));
      if (entry.author) {
        name.appendChild(el('span', 'mod-author', 'by ' + entry.author));
      }
      main.appendChild(name);
      main.appendChild(el('div', 'mod-desc', entry.description || ''));

      var tags = el('div', 'mod-tags');
      var env = modEnvLabel(entry);
      if (env) tags.appendChild(el('span', 'mod-chip', env));
      var loaders = [];
      (entry.categories || []).forEach(function (raw) {
        var key = String(raw).toLowerCase();
        if (MOD_LOADERS[key]) {
          loaders.push(MOD_LOADERS[key]);
        } else if (tags.children.length < 5) {
          tags.appendChild(el('span', 'mod-chip', String(raw)));
        }
      });
      loaders.forEach(function (label) {
        tags.appendChild(el('span', 'mod-chip mod-chip-loader', label));
      });
      main.appendChild(tags);
      card.appendChild(main);

      var side = el('div', 'mod-side');
      var stats = el('div', 'mod-stats');
      stats.appendChild(el('span', 'mod-stat', '⤓ ' + compactNum(entry.downloads)));
      if (Number(entry.follows) > 0) {
        stats.appendChild(el('span', 'mod-stat', '♥ ' + compactNum(entry.follows)));
      }
      side.appendChild(stats);
      var ago = timeAgo(entry.updated);
      if (ago) side.appendChild(el('div', 'mod-time', ago));
      actionButton(side, '安装', 'primary', function () {
        openDlModal(entry);
      });
      card.appendChild(side);

      host.appendChild(card);
    });
  }

  async function openDlModal(entry) {
    mdState.project = entry.id;
    mdState.title = entry.title || entry.id;
    $('dl-title').textContent = '安装 · ' + mdState.title;
    $('dl-version').innerHTML = '<option value="">读取版本中…</option>';
    show($('dl-modal'));
    try {
      var path = '/api/mod-download/versions?project=' + encodeURIComponent(entry.id)
        + '&loader=' + encodeURIComponent($('md-loader').value)
        + '&version=' + encodeURIComponent($('md-version').value.trim());
      var data = await api('GET', path);
      var versions = data.versions || [];
      $('dl-version').innerHTML = '';
      if (!versions.length) {
        $('dl-version').appendChild(el('option', '', '没有匹配版本'));
      }
      versions.forEach(function (version) {
        var option = document.createElement('option');
        option.value = version.id;
        option.textContent = version.version + ' · ' + version.filename;
        $('dl-version').appendChild(option);
      });
      await loadDlTargets();
      updateDlPreview();
    } catch (error) {
      toast('读取版本失败：' + error.message, true);
    }
  }

  async function loadDlTargets() {
    var select = $('dl-instance');
    select.innerHTML = '';
    var data = await api('GET', '/api/mod-download/targets');
    var instances = data.instances || [];
    if (!instances.length) {
      select.appendChild(el('option', '', '还没有实例'));
      return;
    }
    instances.forEach(function (instance) {
      var option = document.createElement('option');
      option.value = instance.id;
      option.textContent = instance.name + '（' + instance.engine + '）';
      option.setAttribute('data-mods-dir', instance.mods_dir || 'mods');
      select.appendChild(option);
    });
    syncDlPath();
  }

  function syncDlPath() {
    var select = $('dl-instance');
    var option = select.options[select.selectedIndex];
    $('dl-path').value = option ? (option.getAttribute('data-mods-dir') || 'mods') : 'mods';
    dlState.browsePath = $('dl-path').value.trim().replace(/^\/+|\/+$/g, '');
    $('dl-browse-box').classList.add('hidden');
    updateDlPreview();
  }

  function dlInstance() {
    var select = $('dl-instance');
    return select.options[select.selectedIndex] ? select.value : '';
  }

  function updateDlPreview() {
    var option = $('dl-version').options[$('dl-version').selectedIndex];
    var file = option ? option.textContent.split(' · ').slice(1).join(' · ') : '';
    $('dl-preview').textContent = mdState.title + '\n版本：' + (option ? option.textContent : '-')
      + '\n目标：' + (dlInstance() || '-') + ' / ' + ($('dl-path').value || '-') + '/'
      + (file ? '\n文件：' + file : '');
  }

  async function browseDlDir(path) {
    var id = dlInstance();
    if (!id) {
      toast('请先选择实例', true);
      return;
    }
    var value = (path === undefined ? $('dl-path').value : path)
      .trim().replace(/^\/+|\/+$/g, '');
    try {
      var data = await api('GET', '/api/instances/' + encodeURIComponent(id)
        + '/files?path=' + encodeURIComponent(value));
      dlState.browsePath = data.path || '';
      $('dl-breadcrumb').textContent = (dlState.browsePath || '根目录') + '/';
      $('dl-path').value = dlState.browsePath || '';
      renderDlBrowse(data.items || []);
      $('dl-browse-box').classList.remove('hidden');
      updateDlPreview();
    } catch (error) {
      toast('浏览目录失败：' + error.message, true);
    }
  }

  function renderDlBrowse(items) {
    var host = $('dl-browse-list');
    host.innerHTML = '';
    var up = el('div', 'file-row up');
    up.appendChild(el('span', 'file-icon', '↑'));
    up.appendChild(el('span', 'file-name', '返回上级'));
    up.onclick = function () {
      var parent = dlState.browsePath.split('/').slice(0, -1).join('/');
      browseDlDir(parent).catch(function (error) {
        toast(error.message, true);
      });
    };
    host.appendChild(up);
    var dirs = items.filter(function (item) { return item.dir; });
    if (!dirs.length) {
      host.appendChild(el('div', 'muted', '当前目录没有子文件夹'));
      return;
    }
    dirs.forEach(function (item) {
      var row = el('div', 'file-row');
      row.appendChild(el('span', 'file-icon', '📁'));
      row.appendChild(el('span', 'file-name', item.name));
      var actions = el('span', 'file-actions');
      actionButton(actions, '进入', 'ghost', function () { browseDlDir(item.path); });
      actionButton(actions, '选择此目录', 'primary', function () {
        $('dl-path').value = item.path;
        $('dl-browse-box').classList.add('hidden');
        updateDlPreview();
      });
      row.appendChild(actions);
      host.appendChild(row);
    });
  }

  async function confirmDl() {
    var option = $('dl-version').options[$('dl-version').selectedIndex];
    if (!option || !option.value) {
      toast('没有可安装的模组版本', true);
      return;
    }
    var id = dlInstance();
    if (!id) {
      toast('请先选择实例', true);
      return;
    }
    var versions = await api('GET', '/api/mod-download/versions?project=' + encodeURIComponent(mdState.project)
      + '&loader=' + encodeURIComponent($('md-loader').value)
      + '&version=' + encodeURIComponent($('md-version').value.trim()));
    var picked = (versions.versions || []).find(function (row) { return row.id === option.value; });
    if (!picked) {
      toast('版本信息已失效，请重新打开', true);
      return;
    }
    var confirm = $('dl-confirm');
    confirm.disabled = true;
    confirm.textContent = '下载中…';
    try {
      var result = await api('POST', '/api/mod-download/install', {
        instance: id,
        path: $('dl-path').value.trim() || 'mods',
        url: picked.url,
        filename: picked.filename
      });
      toast('已下载 ' + result.file + ' 到 ' + result.path + '/');
      hide($('dl-modal'));
    } catch (error) {
      toast('下载失败：' + error.message, true);
    } finally {
      confirm.disabled = false;
      confirm.textContent = '下载安装';
    }
  }

  /* ---------------- 0.8.7：快捷指令 / 快捷入口 ---------------- */
  // 所有按钮都落到实例控制台：命令类弹窗确认后发送，入口类直接打开现有抽屉。

  var shortcutsState = { item: null, command: null };

  var SHORTCUT_GROUPS = [
    {
      title: '游戏规则类 | 1.7.10–1.21.10',
      items: [
        { label: '死亡掉落设置', cmd: '/gamerule keepInventory {value}',
          choices: [['false', '允许死亡掉落'], ['true', '死亡不掉落']] },
        { label: '火势蔓延设置', cmd: '/gamerule doFireTick {value}',
          choices: [['true', '火焰蔓延'], ['false', '火焰不蔓延']] },
        { label: '防爆炸破坏设置', cmd: '/gamerule mobGriefing {value}',
          choices: [['true', '允许生物破坏'], ['false', '防止爆炸 / 生物破坏']] },
        { label: '生物生成设置', cmd: '/gamerule doMobSpawning {value}',
          choices: [['true', '允许自然生成'], ['false', '禁止自然生成']] },
        { label: '幻翼生成设置', cmd: '/gamerule doInsomnia {value}',
          choices: [['true', '允许生成幻翼'], ['false', '禁止生成幻翼']] }
      ]
    },
    {
      title: '游戏规则类 | 1.21.11+',
      items: [
        { label: '死亡掉落设置', cmd: '/gamerule keepInventory {value}',
          choices: [['false', '允许死亡掉落'], ['true', '死亡不掉落']] },
        { label: '火势蔓延设置', cmd: '/gamerule doFireTick {value}',
          choices: [['true', '火焰蔓延'], ['false', '火焰不蔓延']] },
        { label: '防爆炸破坏设置', cmd: '/gamerule mobGriefing {value}',
          choices: [['true', '允许生物破坏'], ['false', '防止爆炸 / 生物破坏']] },
        { label: '生物生成设置', cmd: '/gamerule doMobSpawning {value}',
          choices: [['true', '允许自然生成'], ['false', '禁止自然生成']] },
        { label: '幻翼生成设置', cmd: '/gamerule doInsomnia {value}',
          choices: [['true', '允许生成幻翼'], ['false', '禁止生成幻翼']] }
      ]
    },
    {
      title: '快捷指令类',
      items: [
        { label: '开启白名单', cmd: '/whitelist on' },
        { label: '关闭白名单', cmd: '/whitelist off' },
        { label: '给予白名单', cmd: '/whitelist add {player}', player: true },
        { label: '设置管理员', cmd: '/op {player}', player: true },
        { label: '禁用管理员', cmd: '/deop {player}', player: true },
        { label: '查看在线玩家', cmd: '/list' },
        { label: '查看地图种子', cmd: '/seed' },
        { label: '封禁玩家ID', cmd: '/ban {player}', player: true },
        { label: '解封玩家ID', cmd: '/pardon {player}', player: true },
        { label: '踢出玩家', cmd: '/kick {player}', player: true },
        { label: '设置创造模式', cmd: '/gamemode creative {player}', player: true },
        { label: '设置生存模式', cmd: '/gamemode survival {player}', player: true },
        { label: '设置冒险模式', cmd: '/gamemode adventure {player}', player: true },
        { label: '设置观察者', cmd: '/gamemode spectator {player}', player: true }
      ]
    },
    {
      title: '环境与世界控制',
      items: [
        { label: '设置天气', cmd: '/weather {value} 600',
          choices: [['clear', '晴天'], ['rain', '下雨'], ['thunder', '雷暴']] },
        { label: '设置时间', cmd: '/time set {value}',
          choices: [['day', '白天'], ['noon', '正午'], ['night', '夜晚'], ['midnight', '午夜']] },
        { label: '修改难度', cmd: '/difficulty {value}',
          choices: [['peaceful', '和平'], ['easy', '简单'], ['normal', '普通'], ['hard', '困难']] },
        { label: '时间冻结控制', cmd: '/gamerule doDaylightCycle {value}',
          choices: [['true', '冻结昼夜'], ['false', '恢复昼夜']] },
        { label: '立即清理掉落物', cmd: '/kill @e[type=item]',
          note: '删除全服所有掉落物，不可撤销。' },
        { label: '设置世界边界', cmd: '/worldborder set {value}',
          choices: [['100', '100 格'], ['500', '500 格'], ['1000', '1000 格'], ['5000', '5000 格']] }
      ]
    },
    {
      title: '快捷入口',
      items: [
        { label: '快速部署整合包', link: 'setup' },
        { label: '游戏设置', link: 'settings' },
        { label: '模组中心', link: 'mods' },
        { label: '玩家管理', link: 'players' }
      ]
    }
  ];

  function luckPermsGroup(title) {
    var perms = [
      ['传送(tp)', 'minecraft.command.teleport'],
      ['传送(teleport)', 'minecraft.command.teleport.other'],
      ['游戏难度', 'minecraft.command.difficulty'],
      ['游戏模式', 'minecraft.command.gamemode'],
      ['游戏规则', 'minecraft.command.gamerule'],
      ['修改天气', 'minecraft.command.weather'],
      ['修改时间', 'minecraft.command.time'],
      ['给予玩家物品', 'minecraft.command.give']
    ];
    return {
      title: title,
      items: perms.map(function (row) {
        return {
          label: row[0],
          cmd: 'lp user {player} permission set ' + row[1] + ' true',
          player: true,
          note: '需要服务端已安装 LuckPerms；命令对全局玩家权限生效。'
        };
      })
    };
  }

  function openShortcuts(item) {
    shortcutsState.item = item;
    $('shortcuts-title').textContent = '快捷指令 · ' + (item.name || item.id);
    $('shortcuts-crumb').textContent = item.engine === 'fabric' ? 'Fabric / Java' : 'Horizon / Rust';
    fillNote($('shortcuts-note'), '命令按钮会把指令写入实例控制台；需要实例正在运行才会被执行。'
      + '「快捷入口」直接打开对应的管理面板。');
    renderShortcuts();
    show($('shortcuts'));
  }

  function closeShortcuts() {
    hide($('shortcuts'));
    hide($('cmd-modal'));
    shortcutsState.item = null;
    shortcutsState.command = null;
  }

  function renderShortcuts() {
    var host = $('shortcuts-list');
    host.innerHTML = '';
    var groups = SHORTCUT_GROUPS.slice();
    groups.push(luckPermsGroup('LuckPerms-(Neo)Forge | 全局玩家权限'));
    groups.push(luckPermsGroup('LuckPerms-Fabric | 全局玩家权限'));
    groups.forEach(function (group) {
      var box = el('div', 'shortcut-group');
      box.appendChild(el('h4', 'shortcut-title', group.title));
      var row = el('div', 'shortcut-row');
      group.items.forEach(function (item) {
        var button = el('button', 'ghost', item.label);
        button.type = 'button';
        button.onclick = function () {
          if (item.link) {
            openShortcutLink(item.link);
          } else {
            openCommandDialog(item);
          }
        };
        row.appendChild(button);
      });
      box.appendChild(row);
      host.appendChild(box);
    });
  }

  function openShortcutLink(key) {
    var item = shortcutsState.item;
    if (!item) {
      return;
    }
    if (key === 'setup') {
      if (item.engine !== 'fabric') {
        toast('在线搭建仅用于 Fabric 实例', true);
        return;
      }
      hide($('shortcuts'));
      openSetup(item);
    } else if (key === 'settings') {
      hide($('shortcuts'));
      openSettings(item);
    } else if (key === 'mods') {
      hide($('shortcuts'));
      openMods(item);
    } else if (key === 'players') {
      hide($('shortcuts'));
      openPlayers(item);
    }
  }

  function openCommandDialog(def) {
    shortcutsState.command = def;
    $('cmd-title').textContent = def.label;
    $('cmd-note').textContent = def.note || '确认后命令会写入该实例的控制台。';
    var choice = $('cmd-choice');
    choice.innerHTML = '';
    (def.choices || []).forEach(function (pair) {
      var option = document.createElement('option');
      option.value = pair[0];
      option.textContent = pair[1];
      choice.appendChild(option);
    });
    choice.classList.toggle('hidden', !(def.choices && def.choices.length));
    $('cmd-choice-label').classList.toggle('hidden', !(def.choices && def.choices.length));
    $('cmd-player').classList.toggle('hidden', !def.player);
    $('cmd-player-label').classList.toggle('hidden', !def.player);
    if (def.player) {
      $('cmd-player').value = '';
    }
    updateCommandPreview();
    show($('cmd-modal'));
  }

  function commandPreview() {
    var def = shortcutsState.command;
    if (!def) {
      return '';
    }
    var value = $('cmd-choice').value || '';
    var player = ($('cmd-player').value || '').trim();
    return def.cmd.replace('{value}', value).replace('{player}', player || '<玩家>');
  }

  function updateCommandPreview() {
    $('cmd-preview').textContent = commandPreview();
  }

  async function sendShortcutCommand() {
    var def = shortcutsState.command;
    var item = shortcutsState.item;
    if (!def || !item) {
      return;
    }
    var player = ($('cmd-player').value || '').trim();
    if (def.player && !player) {
      toast('请先填写玩家 ID', true);
      return;
    }
    var line = commandPreview();
    if (consoleView.id !== item.id) {
      consoleView.id = item.id;
      consoleView.name = item.name || item.id;
      consoleView.seq = 0;
    }
    var send = $('cmd-send');
    send.disabled = true;
    try {
      await api('POST', consoleBase(), { line: line });
      toast('已发送：' + line);
      hide($('cmd-modal'));
    } catch (error) {
      toast('发送失败：' + error.message, true);
    } finally {
      send.disabled = false;
    }
  }

  /* ---------------- 0.7.1：控制台页（侧边导航排版） ---------------- */

  var cpState = { item: null, seq: 0, timer: null, tick: 0, openedAt: 0 };

  function closeConsole() {
    if (cpState.timer) {
      window.clearInterval(cpState.timer);
      cpState.timer = null;
    }
    $('console-page').classList.add('hidden');
    document.body.classList.remove('cp-open');
    cpState.item = null;
    cpState.seq = 0;
  }

  function openConsole(item) {
    // 0.9.3：从「服务器列表」点实例名直接进控制台，先把列表抽屉收起来，
    // 否则抽屉盖在控制台上，看起来像点了没反应。
    hideAllDrawers(null);
    var nav = $('mobile-nav');
    if (nav) {
      Array.prototype.forEach.call(nav.querySelectorAll('.mnav'), function (button) {
        button.classList.toggle('on', button.getAttribute('data-mnav') === 'servers');
      });
    }
    cpState.item = item;
    cpState.seq = 0;
    cpState.tick = 0;
    cpState.openedAt = Date.now();
    document.body.classList.add('cp-open');
    $('console-page').classList.remove('hidden');
    $('cp-name').textContent = item.name || item.id;
    var running = item.phase === 'running';
    $('cp-status').textContent = running ? '在线' : '已停止';
    $('cp-status').className = 'pill ' + (running ? 'running' : 'stopped');
    cpSyncButtons(running ? 'running' : 'stopped');
    var address = '';
    try {
      address = ($('lan-url').dataset.url || '').trim();
    } catch (error) {
      address = '';
    }
    var host = address ? address.replace(/^https?:\/\//, '').split('/')[0] : '-';
    var updateSub = function () {
      var seconds = Math.floor((Date.now() - cpState.openedAt) / 1000);
      var hours = Math.floor(seconds / 3600);
      var minutes = Math.floor((seconds % 3600) / 60);
      $('cp-sub').textContent = '游戏地址 ' + host + ':' + (item.game_port || '-')
        + ' · 服务器 ID ' + item.id + ' · 运行时间 ' + hours + 'h ' + minutes + 'm'
        + ' · ' + engineLabel(item) + (item.game_version ? ' ' + item.game_version : '');
    };
    updateSub();
    cpState.updateSub = updateSub;
    $('cp-version').textContent = (item.game_version || '-')
      + (item.loader_version ? ' · Loader ' + item.loader_version : '');
    $('cp-log').textContent = '';
    $('cp-cmd').value = '';
    var manageRow = $('cp-manage-row');
    manageRow.innerHTML = '';
    var manage = [
      ['文件', 'primary', function () { openFiles(item); }],
      ['设置', 'primary', function () { openSettings(item); }],
      ['备份', 'primary', function () { openBackups(item); }],
      ['白名单', 'ghost', function () { openWhitelist(item); }],
      ['Mods', 'ghost', function () { openMods(item); }],
      ['快捷指令', 'ghost', function () { openShortcuts(item); }]
    ];
    if (item.engine === 'fabric') {
      manage.splice(1, 0,
        ['在线搭建', 'primary', function () { openSetup(item); }],
        ['启动文件', 'ghost', function () { openLaunch(item); }]);
    }
    manage.forEach(function (spec) {
      actionButton(manageRow, spec[0], spec[1], spec[2]);
    });
    cpPoll();
    cpMetrics();
    cpOnline();
    if (cpState.timer) {
      window.clearInterval(cpState.timer);
    }
    cpState.timer = window.setInterval(function () {
      cpState.tick++;
      cpPoll();
      if (cpState.tick % 4 === 0) {
        cpMetrics();
        cpOnline();
      }
      if (cpState.tick % 25 === 0 && cpState.updateSub) {
        cpState.updateSub();
      }
    }, 1200);
  }

  function cpBase() {
    return '/api/instances/' + encodeURIComponent(cpState.item ? cpState.item.id : '');
  }

  function cpLine(row) {
    var text = row.text || '';
    var line = document.createElement('div');
    var match = text.match(/^(\[[0-9][0-9]:[0-9][0-9]:[0-9][0-9][^\]]*\])/);
    var time = document.createElement('span');
    time.className = 'cp-ts';
    time.textContent = match ? (match[1] + ' ') : '';
    line.appendChild(time);
    var lower = text.toLowerCase();
    var level = lower.indexOf('error') >= 0 || lower.indexOf('exception') >= 0
      ? 'error'
      : (lower.indexOf('warn') >= 0 ? 'warn' : 'info');
    var tag = document.createElement('span');
    tag.className = 'cp-level cp-lv-' + level;
    tag.textContent = level === 'error' ? '[错 误] ' : (level === 'warn' ? '[警 告] ' : '[日 志] ');
    line.appendChild(tag);
    var body = document.createElement('span');
    body.className = 'cp-lv-' + level;
    body.textContent = match ? text.slice(match[1].length).trimStart() : text;
    line.appendChild(body);
    return line;
  }

  async function cpPoll() {
    if (!cpState.item) {
      return;
    }
    try {
      var data = await api('GET', cpBase() + '/console?since=' + cpState.seq + '&limit=800');
      if (!cpState.item) {
        return;
      }
      var out = $('cp-log');
      (data.lines || []).forEach(function (row) {
        if (row.text) {
          out.appendChild(cpLine(row));
        }
        if (row.seq) {
          cpState.seq = row.seq;
        }
      });
      if (out.textContent.length > INLINE_MAX_CHARS) {
        out.textContent = out.textContent.slice(-INLINE_MAX_CHARS);
      }
      out.scrollTop = out.scrollHeight;
    } catch (error) {
      if ($('cp-log').textContent === '') {
        $('cp-log').textContent = '读取失败：' + error.message;
      }
    }
  }

  async function cpMetrics() {
    try {
      var data = await api('GET', '/api/metrics');
      var cpu = data.cpu || {};
      var ram = data.ram || {};
      var storage = (data.storage || [])[0] || {};
      $('cp-cpu').textContent = (cpuSourceLabel(cpu) + (Number(cpu.percent) || 0).toFixed(1)
        + '% / ' + ((Number(cpu.cores) || 0) * 100) + '%');
      $('cp-ram').textContent = fmtBytes(ram.used) + ' / ' + fmtBytes(ram.total);
      $('cp-disk').textContent = fmtBytes(storage.used) + ' / ' + fmtBytes(storage.total);
    } catch (error) {
      /* 资源卡读取失败就保持上一次的值 */
    }
  }

  function cpuSourceLabel(cpu) {
    return cpu.source === 'stat' ? '' : '≈';
  }

  async function cpOnline() {
    if (!cpState.item) {
      return;
    }
    try {
      var data = await api('GET', cpBase() + '/players');
      $('cp-online').textContent = '在线人数 ' + (Number(data.online_count) || 0)
        + (Number(data.max_players) ? ' / ' + data.max_players : '');
    } catch (error) {
      $('cp-online').textContent = '在线人数 -';
    }
  }

  /* ---------------- 0.8.8：设计稿对应的手机底部导航 ---------------- */
  // 首页 / 服务器列表 / 设置三个入口都落在现有面板能力上，不引入新页面。

  function setupMobileNav() {
    var nav = $('mobile-nav');
    if (!nav) {
      return;
    }
    function activate(key) {
      Array.prototype.forEach.call(nav.querySelectorAll('.mnav'), function (button) {
        button.classList.toggle('on', button.getAttribute('data-mnav') === key);
      });
    }
    function leaveConsole() {
      if (document.body.classList.contains('cp-open')) {
        closeConsole();
      }
    }
    Array.prototype.forEach.call(nav.querySelectorAll('.mnav'), function (button) {
      button.onclick = function () {
        var key = button.getAttribute('data-mnav');
        activate(key);
        if (key === 'home') {
          leaveConsole();
          hideAllDrawers(null);
          window.scrollTo({ top: 0, behavior: 'smooth' });
        } else if (key === 'servers') {
          leaveConsole();
          openServersPage();
        } else if (key === 'tunnel') {
          leaveConsole();
          openTunnelPage();
        } else if (key === 'mods') {
          leaveConsole();
          openModDownload();
        } else if (key === 'qqbot') {
          leaveConsole();
          openQqBotPage();
        } else if (key === 'device') {
          leaveConsole();
          openDevicePage();
        } else if (key === 'settings') {
          openAppSettings();
        }
      };
    });
    activate('home');

    var lastY = window.scrollY || 0;
    window.addEventListener('scroll', function () {
      var y = window.scrollY || 0;
      if (y < 48) {
        document.body.classList.remove('scroll-down');
      } else if (y - lastY > 6) {
        document.body.classList.add('scroll-down');
      } else if (lastY - y > 6) {
        document.body.classList.remove('scroll-down');
      }
      lastY = y;
    }, { passive: true });
  }

  function setupGlobalSidebar() {
    var source = document.querySelector('#console-page .cp-side');
    var host = document.getElementById('console-page');
    if (!source || !host || document.getElementById('app-side')) {
      return;
    }
    var aside = document.createElement('aside');
    aside.id = 'app-side';
    aside.className = 'cp-side app-side';
    aside.innerHTML = source.innerHTML;
    document.body.insertBefore(aside, host);
    var toggle = document.getElementById('nav-toggle');
    if (toggle) {
      toggle.onclick = function () {
        aside.classList.toggle('open');
      };
    }
  }

  /* 0.8.9：浏览器端设置页（左栏「设置」），按手机设置页顺序排列。 */
  function hideAllDrawers(except) {
    ['moddownload', 'tunnel', 'qqbot', 'files', 'backups', 'mods', 'white', 'players',
      'shortcuts', 'launch', 'app-settings', 'device-page', 'servers-page'].forEach(function (id) {
      var node = $(id);
      if (node && node !== except && !node.classList.contains('hidden')) {
        hide(node);
      }
    });
    document.body.classList.remove('tunnel-open');
  }

  function refreshSettingsTunnel() {
    var node = $('app-settings-tunnel-state');
    if (!node) {
      return;
    }
    api('GET', '/api/tunnel').then(function (data) {
      if (!data || !data.has_token) {
        node.textContent = '未登录：先在上方填访问密钥';
        return;
      }
      var parts = [data.running ? '运行中' : '未运行'];
      if (data.address) {
        parts.push(data.address);
      }
      if (data.tunnel) {
        parts.push('隧道 ' + data.tunnel);
      }
      if (data.autostart) {
        parts.push('开机自动连接');
      }
      node.textContent = parts.join(' · ');
    }).catch(function (error) {
      node.textContent = '读取失败：' + error.message;
    });
  }

  function openServersPage() {
    var page = $('servers-page');
    if (!page) {
      return;
    }
    hideAllDrawers(page);
    show(page);
    renderStatus(state.status || {});
  }

  function refreshSettingsApiKey() {
    var node = $('app-settings-apikey-state');
    if (!node) {
      return;
    }
    syncApiKeyLockUi();
    api('GET', '/api/auth/status').then(function (data) {
      var local = getApiKey();
      if (!data || !data.configured) {
        node.textContent = '未启用：局域网内任何人都能控制节点，建议生成密钥。';
      } else {
        node.textContent = '已启用 ' + (data.hint || '')
          + (local ? '（本机已保存）' : '（本机未保存，请填入密钥）');
      }
    }).catch(function (error) {
      node.textContent = '读取状态失败：' + error.message;
    });
  }

  /* 1.1.7：设备控制窗口——只下发白名单动作，系统开关由 App 内桥接执行。 */
  var deviceTimer = null;
  function deviceCommand(action, payload) {
    var body = { action: action };
    if (payload) { body.payload = payload; }
    return api('POST', '/api/device/command', body).catch(function (error) {
      toast('设备命令下发失败：' + error.message, true);
    });
  }

  function refreshDeviceStatus() {
    var stateEl = $('device-state');
    if (!stateEl) { return; }
    api('GET', '/api/device/status').then(function (s) {
      if (!s) { return; }
      var parts = [s.online ? '已联网' : '离线'];
      if (s.wifiConnected) { parts.push('Wi-Fi'); }
      if (s.ip) { parts.push(s.ip); }
      if (s.battery) { parts.push('电量 ' + s.battery + '%' + (s.charging ? '（充电中）' : '')); }
      stateEl.textContent = parts.join(' · ');
      var msg = $('device-message');
      if (msg) { msg.textContent = s.message || ''; }
      var brightness = $('device-brightness');
      var brightnessLabel = $('device-brightness-label');
      if (brightness && document.activeElement !== brightness) {
        brightness.value = s.brightness || 50;
      }
      if (brightnessLabel) { brightnessLabel.textContent = (s.brightness || 50) + '%'; }
      var volume = $('device-volume');
      var volumeLabel = $('device-volume-label');
      if (volume && document.activeElement !== volume) {
        volume.value = s.volume || 0;
      }
      if (volumeLabel) { volumeLabel.textContent = (s.volume || 0) + '%'; }
      var autoBtn = $('device-brightness-auto');
      if (autoBtn) { autoBtn.textContent = s.brightnessAuto ? '关闭自动亮度' : '开启自动亮度'; }
      var permBtn = $('device-write-permission');
      if (permBtn) { permBtn.textContent = s.writeSettingsGranted ? '已授权修改系统设置' : '授权修改系统设置'; }
    }).catch(function (error) {
      stateEl.textContent = '读取失败：' + error.message;
    });
  }

  function openDevicePage() {
    var modal = $('device-page');
    if (!modal) { return; }
    hideAllDrawers(modal);
    show(modal);
    refreshDeviceStatus();
    window.clearInterval(deviceTimer);
    deviceTimer = window.setInterval(refreshDeviceStatus, 2000);
  }

  function openAppSettings() {
    var modal = $('app-settings');
    if (!modal) {
      return;
    }
    hideAllDrawers(modal);
    show(modal);
    var lan = (document.getElementById('lan-url').dataset.url || window.__lanUrl || '');
    $('app-settings-lan').textContent = lan || '未能获取局域网地址';
    $('app-settings-version').textContent = 'MC Node 面板 v' + ((state.status && state.status.version) || '-');
    refreshSettingsApiKey();
    syncThemeControls();
    $('app-settings-tunnel').textContent = '读取登录状态…';
    var tokenInput = $('app-settings-token');
    var loginBtn = $('app-settings-login');
    api('GET', '/api/tunnel').then(function (data) {
      if (data && data.has_token) {
        $('app-settings-tunnel').textContent = '已登录 ' + (data.token_hint || '')
          + (data.autostart ? ' · 开机自动连接' : '');
        // 已登录就把密钥输入框收起来，需要换密钥再点「更换密钥」。
        if (tokenInput) { tokenInput.classList.add('hidden'); }
        if (loginBtn) { loginBtn.textContent = '更换密钥'; loginBtn.dataset.mode = 'swap'; }
      } else {
        $('app-settings-tunnel').textContent = '未登录。填 natfrp 访问密钥后即可读取账号下的隧道。';
        if (tokenInput) { tokenInput.classList.remove('hidden'); }
        if (loginBtn) { loginBtn.textContent = '登录 / 保存'; loginBtn.dataset.mode = 'login'; }
      }
    }).catch(function (error) {
      $('app-settings-tunnel').textContent = '读取登录状态失败：' + error.message;
    });
    refreshSettingsTunnel();
  }

  function bindDevicePage() {
    var modal = $('device-page');
    if (!modal) { return; }
    $('device-close').onclick = function () {
      hide(modal);
      window.clearInterval(deviceTimer);
    };
    $('device-brightness').oninput = function () {
      $('device-brightness-label').textContent = this.value + '%';
    };
    $('device-volume').oninput = function () {
      $('device-volume-label').textContent = this.value + '%';
    };
    $('device-brightness-apply').onclick = function () {
      deviceCommand('set_brightness', { value: parseInt($('device-brightness').value, 10) })
        .then(function () { window.setTimeout(refreshDeviceStatus, 600); });
    };
    $('device-brightness-auto').onclick = function () {
      var enable = this.textContent.indexOf('开启') >= 0;
      deviceCommand('brightness_auto', { enabled: enable })
        .then(function () { window.setTimeout(refreshDeviceStatus, 600); });
    };
    $('device-write-permission').onclick = function () {
      deviceCommand('open_write_settings')
        .then(function () { window.setTimeout(refreshDeviceStatus, 600); });
    };
    $('device-volume-apply').onclick = function () {
      deviceCommand('set_volume', { value: parseInt($('device-volume').value, 10) })
        .then(function () { window.setTimeout(refreshDeviceStatus, 600); });
    };
  }

  function bindAppSettings() {
    var modal = $('app-settings');
    if (!modal) {
      return;
    }
    $('app-settings-close').onclick = function () { hide(modal); };
    $('app-settings-copy').onclick = function () {
      copyText(document.getElementById('lan-url').dataset.url || window.__lanUrl || '');
    };
    $('app-settings-theme').onclick = function () {
      cycleTheme();
      syncThemeControls();
    };
    ['theme-panel-color', 'theme-panel-alpha', 'theme-card-color', 'theme-card-alpha'].forEach(function (id) {
      var input = $(id);
      if (input) {
        input.oninput = saveCustomTheme;
      }
    });
    var themeReset = $('theme-reset');
    if (themeReset) {
      themeReset.onclick = function () {
        try {
          window.localStorage.removeItem(CUSTOM_THEME_KEY);
        } catch (error) { /* 忽略 */ }
        document.documentElement.style.removeProperty('--bg');
        document.documentElement.style.removeProperty('--panel');
        syncThemeControls();
        toast('已恢复默认背景');
      };
    }
    var batteryButton = $('app-settings-battery');
    if (batteryButton) {
      batteryButton.onclick = function () {
        toast('手机端：系统设置 → 电池 → 找到「MC Node 面板」→ 允许后台高耗电 / 不限制');
      };
    }
    var autostartButton = $('app-settings-autostart');
    if (autostartButton) {
      autostartButton.onclick = function () {
        toast('小米：权限管理 → 自启动 + 省电策略「无限制」；华为：应用启动管理 → 手动管理；OPPO/vivo：允许后台运行');
      };
    }
    $('app-settings-tunnel-page').onclick = function () {
      hide(modal);
      openTunnelPage();
    };
    var tunnelStart = $('app-settings-tunnel-start');
    if (tunnelStart) {
      tunnelStart.onclick = async function () {
        try {
          await api('POST', '/api/tunnel/start');
          toast('内网穿透已启动');
          refreshSettingsTunnel();
        } catch (error) {
          toast('启动失败：' + error.message, true);
        }
      };
    }
    var tunnelStop = $('app-settings-tunnel-stop');
    if (tunnelStop) {
      tunnelStop.onclick = async function () {
        try {
          await api('POST', '/api/tunnel/stop');
          toast('内网穿透已停止');
          refreshSettingsTunnel();
        } catch (error) {
          toast('停止失败：' + error.message, true);
        }
      };
    }
    $('app-settings-apikey-generate').onclick = async function () {
      if (isApiKeyLocked()) { toast('已锁定，请先解锁', true); return; }
      // 1.0.5：输入框有值则设为自定义密钥，留空则自动生成。
      var input = $('app-settings-apikey');
      var value = input.value.trim();
      try {
        var data = value
          ? await api('POST', '/api/auth/key', { key: value })
          : await api('POST', '/api/auth/key/regenerate', {});
        setApiKey(data.key);
        input.value = '';
        toast(value ? '自定义 API Key 已生成' : '已生成新 API Key');
        openAppSettings();
      } catch (error) {
        toast('生成失败：' + error.message, true);
      }
    };
    $('app-settings-apikey-copy').onclick = function () {
      var key = getApiKey();
      if (!key) {
        toast('本机未保存密钥，请先生成', true);
        return;
      }
      copyText(key);
      toast('API Key 已复制');
    };
    $('app-settings-apikey-clear').onclick = async function () {
      if (isApiKeyLocked()) { toast('已锁定，请先解锁', true); return; }
      try {
        await api('DELETE', '/api/auth/key', {});
        setApiKey('');
        toast('已清除 API Key，恢复免鉴权');
        openAppSettings();
      } catch (error) {
        toast('清除失败：' + error.message, true);
      }
    };
    $('app-settings-apikey-lock').onclick = function () {
      setApiKeyLocked(!isApiKeyLocked());
      toast(isApiKeyLocked() ? 'API Key 已锁定' : 'API Key 已解锁');
    };
    $('app-settings-login').onclick = async function () {
      var input = $('app-settings-token');
      if (this.dataset.mode === 'swap') {
        input.classList.remove('hidden');
        input.focus();
        this.textContent = '保存密钥';
        this.dataset.mode = 'login';
        return;
      }
      var token = input.value.trim();
      if (!token) {
        toast('请先填写访问密钥', true);
        return;
      }
      try {
        // 登录即视为「开机自动连接」，节点重启后会直接拉起隧道。
        await api('POST', '/api/tunnel/config', { token: token, autostart: true });
        $('app-settings-token').value = '';
        toast('登录信息已保存');
        openAppSettings();
      } catch (error) {
        toast('登录失败：' + error.message, true);
      }
    };
  }

  function setActiveNav(key) {
    Array.prototype.forEach.call(document.querySelectorAll('.cp-nav'), function (button) {
      button.classList.toggle('on', button.getAttribute('data-cp') === key);
    });
  }

  function bindConsolePage() {
    Array.prototype.forEach.call(document.querySelectorAll('.cp-nav'), function (button) {
      button.onclick = function () {
        var key = button.getAttribute('data-cp');
        var item = cpState.item;
        setActiveNav(key);
        document.getElementById('app-side').classList.remove('open');
        if (key === 'back') {
          closeConsole();
          if ($('tunnel').classList.contains('tunnel-inline')) {
            closeTunnel();
          }
          setActiveNav('back');
          return;
        }
        if (key === 'console') {
          if (!cpState.item || !document.body.classList.contains('cp-open')) {
            var first = cpState.item
              || (state.status && state.status.instances && state.status.instances[0]);
            if (!first) {
              toast('还没有实例，先新建一个', true);
              return;
            }
            openConsole(first);
          }
          return;
        }
        if (key === 'moddownload') { openModDownload(); return; }
        if (key === 'qqbot') { openQqBotPage(); return; }
        if (key === 'setup') {
          if (!item) { toast('先选择一个服务器', true); return; }
          if (item.engine !== 'fabric') { toast('在线搭建仅用于 Fabric 实例', true); return; }
          openSetup(item);
          return;
        }
        if (key === 'files' || key === 'backups' || key === 'players'
          || key === 'whitelist' || key === 'mods') {
          if (!item) { toast('先选择一个服务器', true); return; }
        }
        if (key === 'files') { openFiles(item); }
        if (key === 'backups') { openBackups(item); }
        if (key === 'players') { openPlayers(item); }
        if (key === 'whitelist') { openWhitelist(item); }
        if (key === 'mods') { openMods(item); }
        if (key === 'tunnel') { openTunnelPage(); }
        if (key === 'metrics' || key === 'create') {
          closeConsole();
          setActiveNav(key);
          if (key === 'create') {
            openCreateModal();
          } else {
            var card = document.getElementById('metrics');
            if (card) { card.scrollIntoView({ behavior: 'smooth', block: 'start' }); }
          }
        }
        if (key === 'theme') { cycleTheme(); }
        if (key === 'refresh') { loadStatus(); loadMetrics(); }
      };
    });
    $('cp-start').onclick = function () { cpAct('start'); };
    $('cp-restart').onclick = function () { cpAct('restart'); };
    $('cp-stop').onclick = function () { cpAct('stop'); };
    $('cp-clear').onclick = async function () {
      if (!cpState.item) { return; }
      try {
        await api('POST', cpBase() + '/console/clear', {});
        $('cp-log').textContent = '';
        cpState.seq = 0;
      } catch (error) {
        toast(error.message, true);
      }
    };
    var send = async function () {
      if (!cpState.item) { return; }
      var text = $('cp-cmd').value.trim();
      if (!text) { return; }
      $('cp-cmd').value = '';
      try {
        await api('POST', cpBase() + '/console', { line: text });
        cpPoll();
      } catch (error) {
        toast(error.message, true);
      }
    };
    $('cp-send').onclick = send;
    $('cp-cmd').onkeydown = function (event) {
      if (event.key === 'Enter') { send(); }
    };
  }

  // 控制台页的 启动/停止/重启：按实例状态启用对应按钮。
  function cpSyncButtons(phase) {
    var running = phase === 'running';
    [['cp-start', 'start'], ['cp-rc-start', 'start'],
     ['cp-stop', 'stop'], ['cp-rc-stop', 'stop'],
     ['cp-restart', 'restart'], ['cp-rc-restart', 'restart']].forEach(function (pair) {
      var btn = $(pair[0]);
      if (!btn) { return; }
      btn.disabled = pair[1] === 'start' ? running : !running;
    });
  }

  function cpApplyPhase(phase) {
    if (!cpState.item) { return; }
    cpState.item.phase = phase;
    var running = phase === 'running';
    $('cp-status').textContent = running ? '在线' : '已停止';
    $('cp-status').className = 'pill ' + (running ? 'running' : 'stopped');
    cpSyncButtons(phase);
  }

  async function cpAct(action) {
    if (!cpState.item) { return; }
    if (action === 'stop') {
      var okStop = await confirmStop(cpState.item.name || cpState.item.id);
      if (!okStop) { return; }
    }
    var id = cpState.item.id;
    try {
      await act(id, action);
      var fresh = null;
      (state.status && state.status.instances || []).forEach(function (row) {
        if (row.id === id) { fresh = row; }
      });
      if (fresh) {
        cpApplyPhase(fresh.phase || 'stopped');
      }
      window.setTimeout(function () { cpMetrics(); cpOnline(); }, 400);
    } catch (error) {
      toast(error.message, true);
    }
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
      label = '等待重启';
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
      // 0.5.0：控制台是面板会话，不随服务端进程断开；守护线程会自动重启。
      toast('服务端进程已退出，控制台保持在线，守护进程正在自动重启', false);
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
      ? '服务端未运行，控制台仍在线；进程重启后即可继续输入命令'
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

  /* ---------------- 0.5.0 在线搭建 ---------------- */
  // 服务端可以从网络自动下载安装。
  // 控制台与节点进程常驻，搭建过程不会打断面板轮询。

  var setupView = { id: '', task: '', timer: null, versions: null, busy: false };

  // 0.5.2：Fabric 全量版本（实测 539 项，含正式版 / 快照 / 实验版）。
  // 入参兼容字符串数组与 [{version, stable}] 对象数组；后者按正式版 /
  // 快照分组渲染，并给每个 option 打 data-version 供搜索框过滤。
  function fillSelect(node, values, selected) {
    node.innerHTML = '';
    var items = (values || []).map(function (value) {
      if (value && typeof value === 'object') {
        return { value: value.version, stable: !!value.stable };
      }
      return { value: String(value), stable: true };
    });
    var grouped = items.some(function (item) { return !item.stable; });
    var groups = grouped
      ? [{ title: '正式版', stable: true }, { title: '快照 / 预发布 / 实验版', stable: false }]
      : [{ title: '', stable: null }];
    groups.forEach(function (group) {
      var matched = items.filter(function (item) {
        return group.stable === null || item.stable === group.stable;
      });
      if (!matched.length) {
        return;
      }
      var parent = node;
      if (group.title) {
        var optgroup = document.createElement('optgroup');
        optgroup.label = group.title + '（' + matched.length + '）';
        node.appendChild(optgroup);
        parent = optgroup;
      }
      matched.forEach(function (item) {
        var option = document.createElement('option');
        option.value = item.value;
        option.textContent = item.value;
        option.setAttribute('data-version', item.value.toLowerCase());
        if (item.value === selected) {
          option.selected = true;
        }
        parent.appendChild(option);
      });
    });
    if (!node.options.length) {
      var fallback = document.createElement('option');
      fallback.value = '26.4';
      fallback.textContent = '26.4';
      fallback.setAttribute('data-version', '26.4');
      node.appendChild(fallback);
    }
  }

  // 版本搜索：539 项下拉在手机上不好翻，输入即过滤（不改选中的值）。
  function filterSetupVersions(keyword) {
    var query = (keyword || '').trim().toLowerCase();
    var node = $('setup-game');
    for (var i = 0; i < node.options.length; i++) {
      var option = node.options[i];
      var hidden = !!query
        && (option.getAttribute('data-version') || '').indexOf(query) < 0;
      option.hidden = hidden;
      option.style.display = hidden ? 'none' : '';
    }
    // 当前选中项被过滤掉时，自动切到第一个可见项，避免误提交隐藏版本。
    var current = node.options[node.selectedIndex];
    if (query && current && current.hidden) {
      for (var j = 0; j < node.options.length; j++) {
        if (!node.options[j].hidden) {
          node.value = node.options[j].value;
          break;
        }
      }
    }
  }

  function setupLog(text) {
    var box = $('setup-log');
    box.textContent += (box.textContent ? '\n' : '') + text;
    box.scrollTop = box.scrollHeight;
  }

  function setSetupLog(lines) {
    var box = $('setup-log');
    box.textContent = (lines || []).join('\n');
    box.scrollTop = box.scrollHeight;
  }

  // 0.5.1 重排：进度条 + 状态徽章，搭建过程一眼可见。
  function setSetupProgress(progress, step, badge, tone) {
    var value = Math.max(0, Math.min(100, Number(progress) || 0));
    $('setup-progress-bar').style.width = value + '%';
    $('setup-percent').textContent = value + '%';
    $('setup-step').textContent = step || '准备中';
    var node = $('setup-badge');
    node.textContent = badge || '准备中';
    node.className = 'modal-badge' + (tone ? ' ' + tone : '');
  }

  async function openSetup(item) {
    setupView.id = item.id;
    setupView.task = '';
    setupView.busy = false;
    setupView.versions = null;
    $('setup-log').textContent = '';
    $('setup-net').textContent = '正在检查手机网络与 Fabric 官方版本列表…';
    $('setup-title').textContent = '在线搭建 · ' + (item.name || item.id);
    // Paper / Purpur / Vanilla / Nukkit / PowerNukkit 直接下官方 jar，不需要 Loader / Installer。
    var engineLower = item.engine ? String(item.engine).toLowerCase() : '';
    var pureJar = engineLower && engineLower !== 'fabric';
    if (engineLower === 'nukkit' || engineLower === 'powernukkit') {
      $('setup-net').textContent = '基岩版服务端（Java 实现）：将下载官方 Nukkit / PowerNukkit jar，兼容基岩客户端，手机 JVM 可直接运行。';
      setupLog('基岩版：官方 BDS 是 x86_64 二进制，arm64 手机无法运行；这里用 Java 实现的 Nukkit/PowerNukkit。');
    }
    $('setup-loader-label').classList.toggle('hidden', pureJar);
    $('setup-installer-label').classList.toggle('hidden', pureJar);
    $('setup-start').disabled = false;
    $('setup-game').disabled = false;
    $('setup-loader').disabled = false;
    $('setup-installer').disabled = false;
    $('setup-filter').value = '';
    $('setup-count').textContent = '正在读取…';
    setSetupProgress(0, '检查网络与版本列表', '准备中');
    show($('setup-modal'));
    setupLog('提示：搭建过程会下载 Fabric 启动器、依赖库与 Mojang 官方 server.jar。');
    try {
      var versions = await api('GET', '/api/setup/versions');
      setupView.versions = versions;
      fillSelect($('setup-game'), versions.game, versions.default_game);
      fillSelect($('setup-loader'), versions.loader, versions.default_loader);
      fillSelect($('setup-installer'), versions.installer, versions.default_installer);
      $('setup-count').textContent = '共 ' + (versions.game_count || (versions.game || []).length)
        + ' 个版本（正式版 ' + (versions.stable_count || 0) + '）'
        + (versions.online ? ' · Fabric 官方实时列表' : ' · 内置兜底列表');
      filterSetupVersions('');
      $('setup-net').textContent = versions.online
        ? '网络正常 · 版本列表来自 Fabric 官方'
        : '暂时连不上 Fabric 官方，已载入内置版本列表，仍可尝试搭建';
      setupLog(versions.note || '');
      setupLog('版本列表已就绪，点「开始搭建」继续。');
      setSetupProgress(0, '版本列表已就绪', '待开始');
    } catch (error) {
      $('setup-net').textContent = '版本列表读取失败：' + error.message + '（已用内置列表兜底）';
      setSetupProgress(0, '使用内置版本列表', '待开始', 'warn');
      $('setup-count').textContent = '内置兜底列表';
      fillSelect($('setup-game'), [
        { version: '26.4', stable: true }, { version: '26.3', stable: true },
        { version: '26.2', stable: true }, { version: '26.1', stable: true },
        { version: '1.21.11', stable: true }, { version: '1.21.1', stable: true },
        { version: '1.20.1', stable: true }
      ], '26.4');
      fillSelect($('setup-loader'), ['0.20.1', '0.19.5', '0.16.9'], '0.20.1');
      fillSelect($('setup-installer'), ['1.1.2', '1.1.1', '1.0.3'], '1.1.2');
      filterSetupVersions('');
      setupLog('错误：' + error.message);
    }
  }

  function closeSetup() {
    if (setupView.timer) {
      window.clearInterval(setupView.timer);
      setupView.timer = null;
    }
    setupView.id = '';
    setupView.task = '';
    setupView.busy = false;
    hide($('setup-modal'));
  }

  async function submitSetup() {
    if (setupView.busy || !setupView.id) {
      return;
    }
    setupView.busy = true;
    $('setup-start').disabled = true;
    try {
      var data = await api('POST',
        '/api/instances/' + encodeURIComponent(setupView.id) + '/setup', {
          game: $('setup-game').value,
          loader: $('setup-loader').value,
          installer: $('setup-installer').value
        });
      setupView.task = data.task;
      setupLog('搭建任务已启动：' + data.task);
      setSetupProgress(0, '搭建任务已启动', '搭建中', 'running');
      $('setup-game').disabled = true;
      $('setup-loader').disabled = true;
      $('setup-installer').disabled = true;
      if (setupView.timer) {
        window.clearInterval(setupView.timer);
      }
      setupView.timer = window.setInterval(pollSetup, 1500);
      await pollSetup();
    } catch (error) {
      toast('启动搭建失败：' + error.message, true);
      setupLog('错误：' + error.message);
      setSetupProgress(0, '启动失败', '失败', 'warn');
      $('setup-game').disabled = false;
      $('setup-loader').disabled = false;
      $('setup-installer').disabled = false;
      setupView.busy = false;
      $('setup-start').disabled = false;
    }
  }

  async function pollSetup() {
    if (!setupView.task) {
      return;
    }
    try {
      var data = await api('GET', '/api/setup/status?task=' + encodeURIComponent(setupView.task));
      setSetupLog(data.logs);
      $('setup-net').textContent = (data.step || '') + ' · ' + (data.progress || 0) + '%';
      setSetupProgress(data.progress || 0, data.step || '搭建中', '搭建中', 'running');
      if (data.state === 'done' || data.state === 'error') {
        if (setupView.timer) {
          window.clearInterval(setupView.timer);
          setupView.timer = null;
        }
        setupView.busy = false;
        $('setup-start').disabled = false;
        $('setup-game').disabled = false;
        $('setup-loader').disabled = false;
        $('setup-installer').disabled = false;
        if (data.state === 'done') {
          setSetupProgress(100, '搭建完成', '已完成', 'ok');
          toast('搭建完成，可以点「启动」开服了');
          loadStatus();
        } else {
          setSetupProgress(data.progress || 0, '搭建失败', '失败', 'warn');
          toast('搭建失败：' + (data.error || '未知错误'), true);
          setupLog('失败：' + (data.error || '未知错误'));
        }
      }
    } catch (error) {
      setupLog('读取任务状态失败：' + error.message);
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

  /* ---------------- 0.2.8 引擎选择与 Fabric 服务端准备 ---------------- */

  var FABRIC_CACHE_KEY = 'mcnode.fabric.games.v1';

  function engineLabel(item) {
    var engine = (item && item.engine) ? String(item.engine).toLowerCase() : '';
    if (engine !== 'horizon' && engine !== 'pumpkin') {
      var names = {
        fabric: 'Fabric', paper: 'Paper', purpur: 'Purpur',
        vanilla: 'Vanilla', spigot: 'Spigot', quilt: 'Quilt',
        nukkit: 'Nukkit（基岩）', powernukkit: 'PowerNukkit（基岩）',
        bds: 'BDS（基岩·仅文件）', bedrock: 'Bedrock（基岩）'
      };
      var game = item.game_version ? ' ' + item.game_version : '';
      var loader = (engine === 'fabric' && item.loader_version)
        ? '（Loader ' + item.loader_version + '）' : '';
      var java = item.java_version ? ' / Java ' + item.java_version : '';
      return (names[engine] || engine || 'Java') + game + loader + java;
    }
    return 'Rust(Horizon)' + (item && item.game_version ? ' ' + item.game_version : ' 26.3');
  }

  function addOption(select, value, text) {
    var option = document.createElement('option');
    option.value = value;
    option.textContent = text;
    select.appendChild(option);
  }

  function fabricEngineInfo() {
    var list = state.engines && state.engines.engines ? state.engines.engines : [];
    for (var i = 0; i < list.length; i++) {
      if (list[i].engine === 'fabric') {
        return list[i];
      }
    }
    return null;
  }

  async function loadEngines() {
    try {
      state.engines = await api('GET', '/api/engines');
    } catch (error) {
      state.engines = null;
    }
    await refreshEngineUi();
  }

  async function refreshEngineUi() {
    var engineSelect = $('new-engine');
    var select = $('new-game');
    var hint = $('new-engine-hint');
    if (!engineSelect || !select || !hint) {
      return;
    }
    var engine = engineSelect.value || 'fabric';
    var info = fabricEngineInfo();
    if (engine === 'horizon') {
      select.innerHTML = '';
      addOption(select, '26.3', '26.3（Rust 引擎锁定此版本）');
      hint.textContent = 'Rust(Horizon) 引擎锁定 26.3，直接使用随包 Rust 资源，不需要 JRE。';
      hint.className = 'port-hint';
      return;
    }
    if (info && info.jre_ready === false) {
      hint.textContent = '注意：随包 JRE 尚未释放完成，Fabric 实例启动会失败（重启 App 继续释放）。';
      hint.className = 'port-hint warn';
    } else {
      hint.textContent = 'Java 版只是运行环境：不联网、不安装，请把电脑上装好的服务端目录整个上传进实例后再启动。';
      hint.className = 'port-hint';
    }
    var games = state.fabricGames;
    if (!state.fabricLoaded) {
      select.innerHTML = '';
      addOption(select, '26.4', '正在获取版本列表…');
      games = await loadFabricGames(info);
    }
    select.innerHTML = '';
    var list = games && games.length ? games : (info && info.fallback_game_versions) || ['26.4'];
    for (var i = 0; i < list.length; i++) {
      addOption(select, list[i], list[i]);
    }
    if (list.indexOf('26.4') >= 0) {
      select.value = '26.4';
    } else if (list.indexOf('26.3') >= 0) {
      select.value = '26.3';
    }
    rememberFabricPick();
  }

  // 0.3.3：不再向 meta.fabricmc.net 拉取版本列表，直接用内置版本，全程零联网。
  async function loadFabricGames(info) {
    state.fabricLoaded = true;
    var fallback = (info && info.fallback_game_versions) || ['26.4'];
    state.fabricGames = fallback;
    return fallback;
  }

  // loader / installer 默认取引擎清单里的最新稳定版。
  function rememberFabricPick() {
    var info = fabricEngineInfo();
    var game = $('new-game').value;
    if (!game) {
      return;
    }
    state.fabricIndex[game] = {
      loader: (info && info.default_loader) || '0.20.1',
      installer: (info && info.default_installer) || '1.1.2'
    };
  }

  function blobToBase64(blob) {
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onload = function () {
        var text = String(reader.result || '');
        var comma = text.indexOf(',');
        resolve(comma >= 0 ? text.slice(comma + 1) : '');
      };
      reader.onerror = function () {
        reject(new Error('读取下载内容失败'));
      };
      reader.readAsDataURL(blob);
    });
  }

  /* ---------------- 0.7.3：新建实例独立弹窗 ---------------- */

  function openCreateModal() {
    show($('create-modal'));
    if (!$('new-port').value.trim()) {
      randomNewPort();
    }
  }

  function closeCreateModal() {
    hide($('create-modal'));
  }

  // 0.3.3：手机不下载、不安装服务端文件，创建实例后直接打开文件管理让玩家放文件。

  async function createInstance() {
    var portText = $('new-port').value.trim();
    var gamePort = portText ? Number(portText) : 0;
    if (portText && (!gamePort || gamePort < 1 || gamePort > 65535)) {
      toast('游戏端口必须在 1-65535 之间，留空则自动随机分配', true);
      return;
    }
    var engineSelect = $('new-engine');
    var engine = engineSelect ? engineSelect.value : 'horizon';
    var gameVersion = $('new-game').value;
    var payload = {
      name: $('new-name').value.trim(),
      motd: $('new-motd').value.trim(),
      game_mode: $('new-mode').value,
      difficulty: $('new-difficulty').value,
      max_players: Number($('new-max').value) || 20,
      view_distance: Number($('new-view').value) || 10,
      online_mode: $('new-online').checked,
      autostart: $('new-autostart').checked,
      game_port: gamePort,
      engine: engine,
      game_version: gameVersion
    };
    if (engine === 'fabric') {
      if (!state.fabricIndex[gameVersion]) {
        rememberFabricPick();
      }
      var pick = state.fabricIndex[gameVersion];
      if (pick) {
        payload.loader_version = pick.loader;
        payload.installer_version = pick.installer;
      }
      // 0.2.9：0 = 交给后端按游戏版本推导；具体版本则固化到实例 meta。
      var javaSelect = $('new-java');
      if (javaSelect) {
        payload.java_version = Number(javaSelect.value) || 0;
      }
    }
    if (!payload.name) {
      toast('请填写实例名称', true);
      return;
    }
    // 0.5.3：存放路径。自定义路径做基础校验，其余交给后端白名单校验。
    var storageDir = selectedStorageDir();
    if (storageDir && (storageDir.indexOf('..') >= 0 || storageDir.indexOf('\\') >= 0)) {
      toast('存放路径不能包含 .. 或反斜杠', true);
      return;
    }
    if (storageDir) {
      payload.storage_dir = storageDir;
    }
    try {
      var created = await api('POST', '/api/instances', payload);
      toast('实例已创建（' + engineLabel(payload) + '）'
        + (storageDir ? '，存放于 ' + storageDir + '/' + (created && created.instance ? created.instance.id : payload.name) : ''));
      $('new-port').value = '';
      $('new-port-hint').textContent = '留空则自动随机分配未占用端口';
      $('new-port-hint').className = 'port-hint';
      closeCreateModal();
      await loadStatus();
      var instanceId = created && created.instance ? created.instance.id : '';
      if (engine === 'fabric' && instanceId) {
        openFiles({ id: instanceId, name: payload.name });
        toast('实例已创建：请把电脑上装好的服务端目录整个上传进来，再点启动');
      }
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
    state.selected = {};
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
    state.selected = {};
    updateSelectionBar();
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
    row.setAttribute('data-path', item.path);

    var check = document.createElement('input');
    check.type = 'checkbox';
    check.className = 'file-check';
    check.checked = !!state.selected[item.path];
    check.setAttribute('aria-label', '选择 ' + item.name);
    check.onchange = function () {
      if (check.checked) {
        state.selected[item.path] = true;
      } else {
        delete state.selected[item.path];
      }
      updateSelectionBar();
    };
    row.appendChild(check);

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
      row.title = '双击进入文件夹';
      row.ondblclick = function () {
        loadDir(item.path).catch(function (error) {
          toast(error.message, true);
        });
      };
      actionButton(actions, '打开', 'ghost', function () {
        loadDir(item.path).catch(function (error) {
          toast(error.message, true);
        });
      });
    } else {
      actionButton(actions, '编辑', 'ghost', function () {
        openFile(item.path);
      });
      actionButton(actions, '下载', 'ghost', function () {
        downloadEntry(item);
      });
    }
    actionButton(actions, '压缩', 'ghost', function () {
      compressOne(item);
    });
    if (!item.dir && /\.zip$/i.test(item.name)) {
      actionButton(actions, '解压', 'primary', function () {
        decompressEntry(item);
      });
      actionButton(actions, '预览', 'ghost', function () {
        previewArchive(item);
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

  /* ---------------- 0.3.3：整目录分块上传（玩家把服务端文件放进来） ---------------- */
  var DIR_CHUNK = 2 * 1024 * 1024; // 单块 2MB，base64 后约 2.7MB

  function setUploadProgress(text) {
    var box = $('files-progress');
    if (!text) {
      box.textContent = '';
      hide(box);
      return;
    }
    box.textContent = text;
    show(box);
  }

  function uploadDirectory() {
    var input = $('files-dir-input');
    input.setAttribute('webkitdirectory', '');
    input.setAttribute('directory', '');
    input.value = '';
    input.click();
  }

  function dirRelative(file) {
    var relative = file.webkitRelativePath || file.name;
    var slash = relative.indexOf('/');
    // 去掉最外层（玩家选中的那个文件夹本身），内容直接落到当前浏览目录。
    relative = slash >= 0 ? relative.slice(slash + 1) : relative;
    if (!relative) {
      return '';
    }
    return state.dir ? state.dir + '/' + relative : relative;
  }

  async function ensureUploadDir(relative, made) {
    var slash = relative.lastIndexOf('/');
    if (slash <= 0) {
      return;
    }
    var dir = relative.slice(0, slash);
    if (made[dir]) {
      return;
    }
    await api('POST', instanceBase() + '/mkdir', { path: dir });
    made[dir] = true;
  }

  async function uploadChunks(file, relative) {
    var offset = 0;
    var first = true;
    while (offset < file.size || first) {
      first = false;
      var blob = file.slice(offset, Math.min(offset + DIR_CHUNK, file.size));
      var data = await blobToBase64(blob);
      var result = await api('POST', instanceBase() + '/upload-chunk', {
        path: relative,
        offset: offset,
        data: data
      });
      offset = result && typeof result.size === 'number' ? result.size : offset + blob.size;
      if (file.size > 0) {
        setUploadProgress('上传 ' + relative + ' · ' + formatSize(offset) + ' / ' + formatSize(file.size));
      }
    }
  }

  async function handleDirUpload(event) {
    var files = Array.prototype.slice.call(event.target.files || []);
    if (!files.length) {
      return;
    }
    var total = 0;
    for (var i = 0; i < files.length; i++) {
      total += files[i].size;
    }
    var made = {};
    var done = 0;
    setUploadProgress('准备上传 ' + files.length + ' 个文件（' + formatSize(total) + '）…');
    try {
      for (var index = 0; index < files.length; index++) {
        var file = files[index];
        var relative = dirRelative(file);
        if (!relative) {
          continue;
        }
        await ensureUploadDir(relative, made);
        await uploadChunks(file, relative);
        done += file.size;
        setUploadProgress('目录上传中 ' + (index + 1) + '/' + files.length
          + ' · ' + formatSize(done) + '/' + formatSize(total) + ' · ' + relative);
      }
      setUploadProgress('');
      toast('服务器目录已放入：' + files.length + ' 个文件。回到实例列表点「启动」。');
      await loadDir(state.dir);
    } catch (error) {
      setUploadProgress('上传中断：' + error.message);
      toast('目录上传失败：' + error.message, true);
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
      var relative = state.dir ? state.dir + '/' + file.name : file.name;
      if (file.size > 8 * 1024 * 1024) {
        await uploadChunks(file, relative);
        setUploadProgress('');
      } else {
        var data = await readAsBase64(file);
        await api('POST', instanceBase() + '/upload', { dir: state.dir, name: file.name, data: data });
      }
      toast('已上传 ' + file.name + '（' + formatSize(file.size) + '）');
      await loadDir(state.dir);
    } catch (error) {
      toast('上传失败：' + error.message, true);
    }
  }

  function readAsBase64(file) {
    return blobToBase64(file);
  }

  /* ---------------- 0.4.1：压缩 / 解压 / 下载 / 浏览器制作压缩包 ---------------- */

  function updateSelectionBar() {
    var count = Object.keys(state.selected).length;
    $('files-selected').textContent = '已选 ' + count + ' 项';
    $('files-compress').disabled = count === 0;
    var rows = document.querySelectorAll('#files-list .file-row[data-path]');
    var checked = 0;
    for (var i = 0; i < rows.length; i++) {
      if (state.selected[rows[i].getAttribute('data-path')]) {
        checked++;
      }
    }
    var all = $('files-select-all');
    all.checked = rows.length > 0 && checked === rows.length;
    all.indeterminate = checked > 0 && checked < rows.length;
  }

  function selectedNames() {
    var prefix = state.dir ? state.dir.length + 1 : 0;
    return Object.keys(state.selected)
      .map(function (path) { return prefix ? path.slice(prefix) : path; })
      .filter(function (name) { return name && name.indexOf('/') < 0; });
  }

  async function runCompress(names, name) {
    setUploadProgress('正在压缩 ' + names.length + ' 项（自动 DEFLATE 压缩）…');
    try {
      var result = await api('POST', instanceBase() + '/compress', {
        dir: state.dir, names: names, name: name
      });
      setUploadProgress('');
      toast('已生成 ' + result.path + '（' + formatSize(result.size) + '，' + result.files
        + ' 个文件），可点该文件的「下载」取回');
      await loadDir(state.dir);
    } catch (error) {
      setUploadProgress('压缩失败：' + error.message);
      toast('压缩失败：' + error.message, true);
    }
  }

  async function compressOne(item) {
    var suggested = item.name.replace(/\.[^.]+$/, '') + '.zip';
    var name = await ask({
      title: '压缩 ' + item.name,
      message: '将在当前目录生成 ZIP（自动 DEFLATE 压缩，压不动自动改用存储模式）',
      input: true, value: suggested, placeholder: 'backup.zip'
    });
    if (!name) {
      return;
    }
    await runCompress([item.name], name);
  }

  async function compressSelected() {
    var names = selectedNames();
    if (!names.length) {
      toast('请先勾选要压缩的文件或文件夹', true);
      return;
    }
    var name = await ask({
      title: '压缩选中',
      message: '已选 ' + names.length + ' 项，将在当前目录生成一个 ZIP（手机上直接制作，无需电脑）',
      input: true, value: 'backup.zip', placeholder: 'backup.zip'
    });
    if (!name) {
      return;
    }
    await runCompress(names, name);
  }

  function downloadEntry(item) {
    var url = instanceBase() + '/download?ui=1&path=' + encodeURIComponent(item.path);
    var link = document.createElement('a');
    link.href = url;
    link.download = item.name;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
  }

  function downloadBlob(blob, name) {
    var url = URL.createObjectURL(blob);
    var link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    window.setTimeout(function () { URL.revokeObjectURL(url); }, 60000);
  }

  function openZipModal(item) {
    return new Promise(function (resolve) {
      var modal = $('zip-modal');
      $('zip-modal-title').textContent = '解压 ' + item.name;
      $('zip-modal-message').textContent = '正在读取压缩包内容…';
      var list = $('zip-modal-list');
      list.innerHTML = '';
      var custom = $('zip-modal-custom');
      custom.value = '';
      var strip = $('zip-modal-strip');
      strip.checked = false;
      strip.disabled = true;

      api('GET', instanceBase() + '/archive?path=' + encodeURIComponent(item.path))
        .then(function (info) {
          var rows = (info && info.items) || [];
          $('zip-modal-message').textContent =
            '共 ' + (info ? info.count : 0) + ' 个条目 / '
            + formatSize(info ? info.total_size : 0) + '。选择解压位置：';
          var shown = rows.slice(0, 40);
          shown.forEach(function (row) {
            var line = document.createElement('div');
            line.textContent = (row.dir ? '📁 ' : '📄 ') + row.name
              + (row.dir ? '' : ' · ' + formatSize(row.size))
              + (row.method === 8 ? ' · DEFLATE' : ' · 存储');
            list.appendChild(line);
          });
          if (rows.length > shown.length) {
            var more = document.createElement('div');
            more.textContent = '… 还有 ' + (rows.length - shown.length) + ' 个条目';
            list.appendChild(more);
          }
          strip.checked = !!(info && info.common_root);
          strip.disabled = !(info && info.common_root);
        })
        .catch(function (error) {
          $('zip-modal-message').textContent = '预览失败：' + error.message + '（仍可尝试解压）';
        });

      function close(result) {
        hide(modal);
        $('zip-modal-ok').onclick = null;
        $('zip-modal-cancel').onclick = null;
        resolve(result);
      }
      $('zip-modal-ok').onclick = function () {
        var radios = document.getElementsByName('zip-target');
        var mode = 'here';
        for (var i = 0; i < radios.length; i++) {
          if (radios[i].checked) {
            mode = radios[i].value;
          }
        }
        var stem = item.name.replace(/\.zip$/i, '');
        var target = '';
        if (mode === 'folder') {
          target = state.dir ? state.dir + '/' + stem : stem;
        } else if (mode === 'custom') {
          var typed = custom.value.trim().replace(/^\/+|\/+$/g, '');
          if (!typed) {
            toast('请填写目录名', true);
            return;
          }
          target = state.dir ? state.dir + '/' + typed : typed;
        }
        close({ target: target, strip: strip.checked });
      };
      $('zip-modal-cancel').onclick = function () { close(null); };
      show(modal);
    });
  }

  async function decompressEntry(item) {
    var options = await openZipModal(item);
    if (!options) {
      return;
    }
    setUploadProgress('正在解压 ' + item.name + '…');
    try {
      var result = await api('POST', instanceBase() + '/decompress', {
        path: item.path, target: options.target, strip: options.strip
      });
      setUploadProgress('');
      toast('已解压 ' + result.files + ' 个文件到 /' + result.target
        + (result.stripped ? '（已去掉最外层文件夹）' : ''));
      await loadDir(state.dir);
    } catch (error) {
      setUploadProgress('解压失败：' + error.message);
      toast('解压失败：' + error.message, true);
    }
  }

  async function previewArchive(item) {
    try {
      var info = await api('GET', instanceBase() + '/archive?path=' + encodeURIComponent(item.path));
      var rows = (info && info.items) || [];
      var lines = rows.slice(0, 60).map(function (row) {
        return (row.dir ? '📁 ' : '📄 ') + row.name
          + (row.dir ? '' : ' · ' + formatSize(row.size));
      });
      if (rows.length > 60) {
        lines.push('… 还有 ' + (rows.length - 60) + ' 个条目');
      }
      await ask({
        title: '压缩包内容 · ' + item.name,
        message: '共 ' + info.count + ' 个条目 / ' + formatSize(info.total_size)
          + '\n' + lines.join('\n'),
        onlyOk: true, confirmText: '关闭'
      });
    } catch (error) {
      toast('预览失败：' + error.message, true);
    }
  }

  async function handleZipUpload(event) {
    var files = Array.prototype.slice.call(event.target.files || []);
    if (!files.length) {
      return;
    }
    for (var i = 0; i < files.length; i++) {
      var file = files[i];
      var relative = state.dir ? state.dir + '/' + file.name : file.name;
      try {
        setUploadProgress('上传压缩包 ' + (i + 1) + '/' + files.length + ' · ' + file.name);
        await uploadChunks(file, relative);
      } catch (error) {
        setUploadProgress('上传中断：' + error.message);
        toast('压缩包上传失败：' + error.message, true);
        return;
      }
    }
    setUploadProgress('');
    toast('已上传 ' + files.length + ' 个压缩包');
    await loadDir(state.dir);
    var last = files[files.length - 1];
    var lastRelative = state.dir ? state.dir + '/' + last.name : last.name;
    var ok = await confirmBox('上传完成',
      '是否立即解压 ' + last.name + '？可先预览内容、选目标目录、去掉最外层文件夹。', false);
    if (ok) {
      await decompressEntry({ name: last.name, path: lastRelative, dir: false });
    }
  }

  /* ---- BROWSER_ZIP_BEGIN ----
     纯 JS 生成 ZIP（STORED + UTF-8 标志），零依赖、零联网：
     让玩家直接在浏览器里把电脑上选中的文件夹打成压缩包，无需 7-Zip。
     节点侧 read_zip 支持 STORED(0)，上传后可直接解压。 */
  var browserCrcTable = null;

  function browserCrc32(bytes) {
    if (!browserCrcTable) {
      browserCrcTable = new Uint32Array(256);
      for (var i = 0; i < 256; i++) {
        var value = i;
        for (var bit = 0; bit < 8; bit++) {
          value = (value & 1) ? (0xEDB88320 ^ (value >>> 1)) : (value >>> 1);
        }
        browserCrcTable[i] = value >>> 0;
      }
    }
    var crc = 0xFFFFFFFF;
    for (var index = 0; index < bytes.length; index++) {
      crc = (crc >>> 8) ^ browserCrcTable[(crc ^ bytes[index]) & 0xFF];
    }
    return (crc ^ 0xFFFFFFFF) >>> 0;
  }

  function browserName(file) {
    var relative = file.webkitRelativePath || file.name || '';
    var slash = relative.indexOf('/');
    // 去掉最外层（玩家选中的那个文件夹本身），包内直接是内容。
    if (slash >= 0) {
      relative = relative.slice(slash + 1);
    }
    relative = relative.replace(/\\/g, '/');
    var parts = relative.split('/').filter(function (part) {
      return part && part !== '.';
    });
    if (!parts.length) {
      return '';
    }
    if (parts.some(function (part) { return part === '..'; })) {
      throw new Error('文件名含 ..，已拒绝');
    }
    return parts.join('/');
  }

  function blobToBytes(blob) {
    if (typeof blob.arrayBuffer === 'function') {
      return blob.arrayBuffer().then(function (buffer) {
        return new Uint8Array(buffer);
      });
    }
    return new Promise(function (resolve, reject) {
      var reader = new FileReader();
      reader.onload = function () { resolve(new Uint8Array(reader.result)); };
      reader.onerror = function () { reject(new Error('读取文件失败')); };
      reader.readAsArrayBuffer(blob);
    });
  }

  async function buildZipFromFiles(files, onProgress) {
    var encoder = new TextEncoder();
    var total = 0;
    for (var t = 0; t < files.length; t++) {
      total += files[t].size;
    }
    if (total > 512 * 1024 * 1024) {
      throw new Error('文件总大小超过 512 MB，浏览器内存不足，请在电脑上用 7-Zip 打包');
    }
    var chunks = [];
    var central = [];
    var offset = 0;
    for (var i = 0; i < files.length; i++) {
      var file = files[i];
      var name = browserName(file);
      if (!name) {
        continue;
      }
      var nameBytes = encoder.encode(name);
      var data = await blobToBytes(file);
      var crc = browserCrc32(data);
      var local = new Uint8Array(30 + nameBytes.length);
      var view = new DataView(local.buffer);
      view.setUint32(0, 0x04034b50, true);
      view.setUint16(4, 20, true);
      view.setUint16(6, 0x0800, true);
      view.setUint16(8, 0, true);
      view.setUint16(10, 0, true);
      view.setUint16(12, 23585, true);
      view.setUint32(14, crc, true);
      view.setUint32(18, data.length, true);
      view.setUint32(22, data.length, true);
      view.setUint16(26, nameBytes.length, true);
      view.setUint16(28, 0, true);
      local.set(nameBytes, 30);
      chunks.push(local);
      chunks.push(data);
      central.push({ nameBytes: nameBytes, crc: crc, size: data.length, offset: offset });
      offset += local.length + data.length;
      if (onProgress) {
        onProgress(i + 1, files.length);
      }
    }
    if (!central.length) {
      throw new Error('没有可打包的文件');
    }
    if (offset > 0xFFFFFFFF) {
      throw new Error('压缩包超过 4 GB');
    }
    var centralOffset = offset;
    for (var c = 0; c < central.length; c++) {
      var entry = central[c];
      var head = new Uint8Array(46 + entry.nameBytes.length);
      var dv = new DataView(head.buffer);
      dv.setUint32(0, 0x02014b50, true);
      dv.setUint16(4, 20, true);
      dv.setUint16(6, 20, true);
      dv.setUint16(8, 0x0800, true);
      dv.setUint16(10, 0, true);
      dv.setUint16(12, 0, true);
      dv.setUint16(14, 23585, true);
      dv.setUint32(16, entry.crc, true);
      dv.setUint32(20, entry.size, true);
      dv.setUint32(24, entry.size, true);
      dv.setUint16(28, entry.nameBytes.length, true);
      dv.setUint16(30, 0, true);
      dv.setUint16(32, 0, true);
      dv.setUint16(34, 0, true);
      dv.setUint16(36, 0, true);
      dv.setUint32(38, 0, true);
      dv.setUint32(42, entry.offset, true);
      head.set(entry.nameBytes, 46);
      chunks.push(head);
      offset += head.length;
    }
    var eocd = new Uint8Array(22);
    var ev = new DataView(eocd.buffer);
    ev.setUint32(0, 0x06054b50, true);
    ev.setUint16(4, 0, true);
    ev.setUint16(6, 0, true);
    ev.setUint16(8, central.length, true);
    ev.setUint16(10, central.length, true);
    ev.setUint32(12, offset - centralOffset, true);
    ev.setUint32(16, centralOffset, true);
    ev.setUint16(20, 0, true);
    chunks.push(eocd);
    return new Blob(chunks, { type: 'application/zip' });
  }
  // ---- BROWSER_ZIP_END ----

  async function handleMakeZip(event) {
    var files = Array.prototype.slice.call(event.target.files || []);
    if (!files.length) {
      return;
    }
    try {
      setUploadProgress('浏览器正在制作压缩包（' + files.length + ' 个文件）…');
      var blob = await buildZipFromFiles(files, function (done, total) {
        setUploadProgress('浏览器制作压缩包 · ' + done + '/' + total + ' …');
      });
      setUploadProgress('');
      var choice = await ask({
        title: '压缩包已制作',
        message: '共 ' + files.length + ' 个文件 / ' + formatSize(blob.size)
          + '。点「上传并解压」把它传到当前目录并解开；点「仅下载」保存到本地。',
        confirmText: '上传并解压',
        cancelText: '仅下载'
      });
      if (choice === true) {
        var zipName = await ask({
          title: '保存到服务器', message: '压缩包文件名',
          input: true, value: 'server.zip', placeholder: 'server.zip'
        });
        if (!zipName) {
          return;
        }
        var relative = state.dir ? state.dir + '/' + zipName : zipName;
        // 只需要 size / slice，避免部分 WebView 不支持 File 构造器。
        var zipFile = {
          size: blob.size,
          slice: function (start, end) { return blob.slice(start, end); }
        };
        setUploadProgress('上传压缩包 ' + zipName + '…');
        await uploadChunks(zipFile, relative);
        setUploadProgress('');
        toast('已上传 ' + zipName);
        await loadDir(state.dir);
        await decompressEntry({ name: zipName, path: relative, dir: false });
      } else {
        downloadBlob(blob, 'server.zip');
        toast('压缩包已下载到本地，可用「上传压缩包」再传进来');
      }
    } catch (error) {
      setUploadProgress('制作失败：' + error.message);
      toast('制作压缩包失败：' + error.message, true);
    }
  }

  /* ---------------- 0.4.3：手动设置启动文件 ---------------- */

  var launch = {
    id: '',
    name: '',
    jars: [],
    conf: {}
  };

  function launchBase() {
    return '/api/instances/' + encodeURIComponent(launch.id) + '/launch';
  }

  function fillJarSelect(selectId, inputId, jars, current, placeholder) {
    var select = $(selectId);
    select.innerHTML = '';
    var blank = document.createElement('option');
    blank.value = '';
    blank.textContent = placeholder;
    select.appendChild(blank);
    for (var i = 0; i < jars.length; i++) {
      var option = document.createElement('option');
      option.value = jars[i].path;
      option.textContent = jars[i].path + '  (' + formatSize(jars[i].size) + ')';
      select.appendChild(option);
    }
    select.value = current || '';
    if (select.selectedIndex < 0) {
      select.selectedIndex = 0;
    }
    select.onchange = function () {
      if (select.value) {
        $(inputId).value = select.value;
      }
    };
  }

  function renderLaunchResult(resolved) {
    var box = $('launch-result');
    var status = $('launch-status');
    box.className = 'launch-result';
    status.className = 'port-hint';
    if (!resolved) {
      status.textContent = '';
      box.textContent = '尚未检测。';
      return;
    }
    var lines = [];
    if (resolved.ok) {
      box.classList.add('ok');
      status.textContent = '✓ 启动文件已就绪，可以回实例列表点「启动」。';
      status.classList.add('ok');
      lines.push('解析成功');
      lines.push('启动 jar：' + (resolved.jar || ''));
      lines.push('主类：' + (resolved.main_class || ''));
      if (resolved.game_jar) {
        lines.push('官方 server.jar：' + resolved.game_jar);
      }
      var notes = resolved.notes || [];
      for (var i = 0; i < notes.length; i++) {
        lines.push('· ' + notes[i]);
      }
    } else {
      box.classList.add('error');
      var first = String(resolved.error || '未知原因').split('\n')[0];
      status.textContent = '✗ 还缺文件：' + first;
      status.classList.add('error');
      lines.push('尚未就绪：');
      lines.push(String(resolved.error || '未知原因'));
    }
    box.textContent = lines.join('\n');
  }

  function renderLaunch(data) {
    launch.jars = (data && data.jars) || [];
    launch.conf = (data && data.conf) || {};
    $('launch-crumb').textContent = (data && data.dir) || '';
    fillNote($('launch-note'), [
      '手动设置启动文件：先把完整服务端上传到实例目录，再在这里选或填。',
      '保存会写入实例目录的 ' + ((data && data.conf_name) || 'mcnode.conf') + '，与在文件管理里直接编辑等价。',
      (data && data.game_jar_hint) || ''
    ].join('\n'));
    $('launch-jar').value = launch.conf.jar || '';
    $('launch-main').value = launch.conf.main || '';
    $('launch-gamejar').value = launch.conf.game_jar || '';
    $('launch-classpath').value = launch.conf.classpath || '';
    $('launch-jvmargs').value = launch.conf.jvm_args || '';
    fillJarSelect('launch-jar-select', 'launch-jar', launch.jars,
      launch.conf.jar, '— 从已上传的 jar 中选择 —');
    fillJarSelect('launch-gamejar-select', 'launch-gamejar', launch.jars,
      launch.conf.game_jar, '— 留空自动定位 —');
    renderLaunchResult(data && data.resolved);
  }

  async function reloadLaunch() {
    try {
      var data = await api('GET', launchBase());
      renderLaunch(data);
    } catch (error) {
      toast('读取启动配置失败：' + error.message, true);
      renderLaunchResult(null);
    }
  }

  async function openLaunch(item) {
    launch.id = item.id;
    launch.name = item.name || item.id;
    $('launch-title').textContent = '启动文件 · ' + launch.name;
    $('launch-result').textContent = '正在检测…';
    show($('launch'));
    await reloadLaunch();
  }

  async function saveLaunch() {
    var body = {
      jar: $('launch-jar').value.trim(),
      main: $('launch-main').value.trim(),
      game_jar: $('launch-gamejar').value.trim(),
      classpath: $('launch-classpath').value.trim(),
      jvm_args: $('launch-jvmargs').value.trim()
    };
    try {
      var data = await api('POST', launchBase(), body);
      renderLaunch(data);
      if (data && data.resolved && data.resolved.ok) {
        toast('启动文件已保存，检测通过');
      } else {
        toast('已保存，但仍缺文件，请看下方诊断', true);
      }
    } catch (error) {
      toast('保存失败：' + error.message, true);
    }
  }

  function detectMainFromJar() {
    var name = $('launch-jar').value.trim();
    for (var i = 0; i < launch.jars.length; i++) {
      if (launch.jars[i].path === name) {
        var main = launch.jars[i].main || '';
        if (main) {
          $('launch-main').value = main;
          toast('已识别主类：' + main);
        } else {
          toast('这个 jar 没有 MANIFEST 主类，留空即可让节点按已知入口类兜底', true);
        }
        return;
      }
    }
    toast('请先在下拉里选一个已上传的 jar', true);
  }

  /* ---------------- 0.3.0：白名单（Horizon / Fabric 通用） ---------------- */
  var whiteState = { id: '', name: '' };

  function whiteRoot() {
    return '/api/instances/' + encodeURIComponent(whiteState.id);
  }

  function switchRow(label, on, handler) {
    var row = document.createElement('div');
    row.className = 'white-switch-row';
    var text = document.createElement('span');
    text.textContent = label;
    var button = document.createElement('button');
    button.type = 'button';
    button.className = on ? 'primary' : 'ghost';
    button.textContent = on ? '已开启' : '已关闭';
    button.onclick = function () {
      handler(!on);
    };
    row.appendChild(text);
    row.appendChild(button);
    return row;
  }

  function copyText(value) {
    var finish = function (ok) {
      toast(ok ? '已复制 ' + value : '复制失败，请手动选中', !ok);
    };
    if (navigator.clipboard && window.isSecureContext) {
      navigator.clipboard.writeText(value).then(function () {
        finish(true);
      }).catch(function () {
        finish(false);
      });
      return;
    }
    var area = document.createElement('textarea');
    area.value = value;
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    var ok = false;
    try {
      ok = document.execCommand('copy');
    } catch (error) {
      ok = false;
    }
    document.body.removeChild(area);
    finish(ok);
  }

  function openWhitelist(item) {
    whiteState.id = item.id;
    whiteState.name = item.name || item.id;
    $('white-title').textContent = '白名单 · ' + whiteState.name;
    $('white-crumb').textContent = '加载中';
    show($('white'));
    loadWhitelist();
  }

  async function loadWhitelist() {
    try {
      renderWhitelist(await api('GET', whiteRoot() + '/whitelist'));
    } catch (error) {
      toast('读取白名单失败：' + error.message, true);
    }
  }

  function renderWhitelist(data) {
    data = data || {};
    var bar = $('white-switch');
    bar.innerHTML = '';
    bar.appendChild(switchRow('启用白名单（server.properties: white-list）', !!data.enabled, function (next) {
      toggleWhitelist(next, null);
    }));
    bar.appendChild(switchRow('踢出已登录但不在名单的玩家（enforce-whitelist）', !!data.enforce, function (next) {
      toggleWhitelist(null, next);
    }));

    $('white-crumb').textContent = (data.enabled ? '已启用' : '未启用')
      + ' · ' + (data.count || 0) + ' 人';

    var note = '白名单读写实例目录下的 server.properties（white-list / enforce-whitelist）与 whitelist.json；'
      + 'Horizon 引擎按这两处校验，改动后需重启实例生效。';
    if (data.online_mode) {
      note += '\n当前 online-mode=true：UUID 来自正版账号，按离线规则推导的 UUID 可能匹配不上。';
    } else {
      note += '\n当前 online-mode=false：按 OfflinePlayer:玩家名 推导离线 UUID，直接填玩家名即可。';
    }
    fillNote($('white-note'), note);

    var box = $('white-list');
    box.innerHTML = '';
    var entries = data.entries || [];
    if (!entries.length) {
      var empty = document.createElement('div');
      empty.className = 'muted';
      empty.textContent = data.enabled
        ? '名单为空：白名单已开启但没有任何玩家，现在谁都进不去，先添加自己的玩家名。'
        : '名单为空（白名单未启用，不影响进服）。';
      box.appendChild(empty);
      return;
    }

    entries.forEach(function (entry) {
      var row = document.createElement('div');
      row.className = 'file-row';

      var icon = document.createElement('span');
      icon.className = 'file-icon';
      icon.textContent = '👤';
      row.appendChild(icon);

      var name = document.createElement('span');
      name.className = 'file-name';
      name.textContent = entry.name;
      row.appendChild(name);

      var uuid = document.createElement('span');
      uuid.className = 'file-size mono';
      uuid.textContent = entry.uuid;
      uuid.title = entry.uuid;
      row.appendChild(uuid);

      var actions = document.createElement('span');
      actions.className = 'file-actions';
      actionButton(actions, '复制 UUID', 'ghost', function () {
        copyText(entry.uuid);
      });
      actionButton(actions, '移除', 'danger', function () {
        removeWhitelistPlayer(entry);
      });
      row.appendChild(actions);

      box.appendChild(row);
    });
  }

  async function toggleWhitelist(enabled, enforce) {
    var body = {};
    if (enabled !== null) {
      body.enabled = enabled;
    }
    if (enforce !== null) {
      body.enforce = enforce;
    }
    try {
      var data = await api('PUT', whiteRoot() + '/whitelist', body);
      renderWhitelist(data.whitelist);
      toast(data.changed ? '已写入 server.properties，重启实例后生效' : '配置未变化');
    } catch (error) {
      toast('保存失败：' + error.message, true);
    }
  }

  async function addWhitelistPlayer() {
    var name = await ask({
      title: '添加玩家到白名单',
      message: '填玩家名。离线模式按 OfflinePlayer:玩家名 推导 UUID。',
      input: true,
      placeholder: '玩家名',
      confirmText: '添加'
    });
    if (name === null || name === '') {
      return;
    }
    try {
      var data = await api('POST', whiteRoot() + '/whitelist', { name: name });
      renderWhitelist(data.whitelist || (await api('GET', whiteRoot() + '/whitelist')));
      toast('已添加 ' + name + '，重启实例后生效');
    } catch (error) {
      toast('添加失败：' + error.message, true);
    }
  }

  async function removeWhitelistPlayer(entry) {
    var ok = await confirmBox('移出白名单', '把 ' + entry.name + '（' + entry.uuid + '）移出白名单？', true);
    if (!ok) {
      return;
    }
    try {
      var data = await api('DELETE', whiteRoot() + '/whitelist', { name: entry.name });
      renderWhitelist(data.whitelist);
      toast('已移除 ' + entry.name + '，重启实例后生效');
    } catch (error) {
      toast('移除失败：' + error.message, true);
    }
  }

  /* ---------------- 0.3.0：Horizon 服务端 Mod（.hmod） ---------------- */
  var modsState = { id: '', name: '' };

  function modsRoot() {
    return '/api/instances/' + encodeURIComponent(modsState.id);
  }

  /* ---------------- 0.6.6：玩家概览 ---------------- */

  var playersState = { id: '', name: '', timer: null, busy: false };

  function playersRoot() {
    return '/api/instances/' + encodeURIComponent(playersState.id) + '/players';
  }

  function openPlayers(item) {
    playersState.id = item.id;
    playersState.name = item.name || item.id;
    $('players-title').textContent = '玩家 · ' + playersState.name;
    $('players-crumb').textContent = '加载中';
    $('players-online').textContent = '读取中…';
    $('players-list').textContent = '';
    $('players-updated').textContent = '';
    show($('players'));
    fillNote($('players-note'), '在线人数来自服务端日志里的加入/离开事件（实例停止后归零）；'
      + '在线时长、死亡次数等来自存档的 stats JSON，服务端写盘后才会更新。'
      + '\n没有产生统计数据的新玩家不会出现在列表里，但会出现在上方在线名单中。');
    loadPlayers();
    if (playersState.timer) {
      window.clearInterval(playersState.timer);
    }
    playersState.timer = window.setInterval(loadPlayers, 5000);
  }

  function closePlayers() {
    hide($('players'));
    if (playersState.timer) {
      window.clearInterval(playersState.timer);
      playersState.timer = null;
    }
  }

  function fmtNum(n) {
    var v = Number(n) || 0;
    return v.toLocaleString ? v.toLocaleString('zh-CN') : String(v);
  }

  async function loadPlayers() {
    if (playersState.busy || !playersState.id) {
      return;
    }
    playersState.busy = true;
    try {
      renderPlayers(await api('GET', playersRoot()));
    } catch (error) {
      $('players-crumb').textContent = '读取失败';
      $('players-online').textContent = error.message;
    } finally {
      playersState.busy = false;
    }
  }

  function playerStat(num, label) {
    var box = document.createElement('div');
    box.className = 'player-stat';
    var value = document.createElement('span');
    value.className = 'ps-num';
    value.textContent = num;
    var caption = document.createElement('span');
    caption.className = 'ps-label';
    caption.textContent = label;
    box.appendChild(value);
    box.appendChild(caption);
    return box;
  }

  function renderPlayers(data) {
    data = data || {};
    var count = Number(data.online_count) || 0;
    var max = Number(data.max_players) || 0;
    var online = data.online || [];
    $('players-crumb').textContent = count + ' 人在线'
      + (online.length ? ' · ' + online.join('、') : '');
    var box = $('players-online');
    box.textContent = '';
    var head = document.createElement('span');
    head.textContent = '在线 ' + count + (max ? ' / ' + max : '') + ' 人';
    box.appendChild(head);
    var sub = document.createElement('span');
    sub.className = 'po-sub';
    sub.textContent = online.length
      ? ('在线玩家：' + online.join('、'))
      : '当前没有玩家在线（来源：' + (data.online_source || '日志') + '）';
    box.appendChild(sub);

    var list = $('players-list');
    list.innerHTML = '';
    var rows = data.players || [];
    if (!rows.length) {
      var empty = document.createElement('div');
      empty.className = 'muted';
      empty.textContent = data.stats_dir
        ? '存档里还没有统计数据。玩家上线玩过之后，服务端会写 stats JSON。'
        : '没找到 world/stats 目录。玩家上线玩过之后，或把完整存档传进来，就能看到统计数据。';
      list.appendChild(empty);
    }
    rows.forEach(function (row) {
      var card = document.createElement('div');
      card.className = 'player-card' + (row.online ? ' online' : '');
      var head2 = document.createElement('div');
      head2.className = 'player-head';
      var name = document.createElement('span');
      name.className = 'player-name';
      name.textContent = (row.name || '玩家') + (row.online ? ' · 在线' : '');
      var uuid = document.createElement('span');
      uuid.className = 'player-uuid';
      uuid.textContent = String(row.uuid || '').replace(/-/g, '').slice(0, 8);
      head2.appendChild(name);
      head2.appendChild(uuid);
      card.appendChild(head2);

      var grid = document.createElement('div');
      grid.className = 'player-grid';
      grid.appendChild(playerStat(row.play_text || '—', '在线时长'));
      grid.appendChild(playerStat(fmtNum(row.deaths), '死亡'));
      grid.appendChild(playerStat(fmtNum(row.mob_kills), '击杀生物'));
      grid.appendChild(playerStat(fmtNum(row.kills), '击杀玩家'));
      grid.appendChild(playerStat(fmtNum(row.mined), '挖掘方块'));
      grid.appendChild(playerStat(fmtNum(row.placed), '放置方块'));
      grid.appendChild(playerStat(fmtNum(row.distance_km) + ' km', '行走距离'));
      grid.appendChild(playerStat(fmtNum(row.jumps), '跳跃'));
      card.appendChild(grid);
      list.appendChild(card);
    });
    $('players-updated').textContent = '刷新于 ' + new Date().toLocaleTimeString('zh-CN');
  }

  /* ---------------- 0.5.4：手动备份与回档 ---------------- */

  var backupsState = { id: '', name: '', timer: null, polling: false };

  function backupsRoot() {
    return '/api/instances/' + encodeURIComponent(backupsState.id) + '/backups';
  }

  function backupModeLabel(mode) {
    if (mode === 'world') {
      return '仅世界';
    }
    if (mode === 'full') {
      return '完整';
    }
    return '未知';
  }

  function formatBackupTime(seconds) {
    if (!seconds) {
      return '未知时间';
    }
    try {
      return new Date(seconds * 1000).toLocaleString();
    } catch (error) {
      return '未知时间';
    }
  }

  function openBackups(item) {
    backupsState.id = item.id;
    backupsState.name = item.name || item.id;
    $('backups-title').textContent = '备份与回档 · ' + backupsState.name;
    $('backups-crumb').textContent = '加载中';
    $('backup-name').value = '';
    $('backup-note-input').value = '';
    $('backup-keep-running').checked = true;
    $('backup-log').textContent = '';
    $('backup-step').textContent = '准备中';
    $('backup-percent').textContent = '0%';
    $('backup-progress-bar').style.width = '0%';
    hide($('backup-progress-box'));
    show($('backups'));
    loadBackups().catch(function (error) {
      toast('读取备份列表失败：' + error.message, true);
    });
  }

  function closeBackups() {
    stopBackupPolling();
    hide($('backups'));
  }

  async function loadBackups() {
    var data = await api('GET', backupsRoot());
    renderBackups(data);
    if (data && data.job && data.job.state === 'running') {
      startBackupPolling();
    }
    return data;
  }

  function renderBackups(data) {
    data = data || {};
    var items = data.items || [];
    $('backups-crumb').textContent = items.length + ' 份 · 共 ' + fmtBytes(data.total_size || 0);
    $('backups-count').textContent = items.length
      ? items.length + ' 份，共 ' + fmtBytes(data.total_size || 0)
      : '还没有备份';
    fillNote($('backups-note'), '备份存放在实例目录的 backups/ 里，是标准 ZIP，可以点「下载」存到电脑上。'
      + '\n回档会覆盖当前世界：系统会先把当前存档自动备份一份（列表里显示为「回档前自动备份」），'
      + '所以回错了还能再回档回来。运行中的服务器会先停服（触发存盘）再操作，完成后自动重启。');

    var box = $('backups-list');
    box.innerHTML = '';
    if (!items.length) {
      var empty = document.createElement('div');
      empty.className = 'muted';
      empty.textContent = '还没有备份。点右上角「立即备份」生成第一份；建议在装 Mod、改配置、升级版本之前各做一次。';
      box.appendChild(empty);
      return;
    }
    items.forEach(function (entry) {
      box.appendChild(backupItem(entry));
    });
  }

  function backupItem(entry) {
    var card = document.createElement('div');
    card.className = 'backup-item';

    var head = document.createElement('div');
    head.className = 'backup-line';
    var name = document.createElement('strong');
    name.className = 'backup-name';
    name.textContent = entry.name || entry.id;
    head.appendChild(name);
    var badge = document.createElement('span');
    badge.className = 'backup-badge mode-' + (entry.mode || 'unknown');
    badge.textContent = backupModeLabel(entry.mode);
    head.appendChild(badge);
    var time = document.createElement('span');
    time.className = 'backup-time';
    time.textContent = formatBackupTime(entry.created_at);
    head.appendChild(time);
    card.appendChild(head);

    var meta = document.createElement('div');
    meta.className = 'backup-meta';
    var parts = [fmtBytes(entry.size || 0)];
    if (entry.raw_bytes) {
      parts.push('原始 ' + fmtBytes(entry.raw_bytes));
    }
    if (entry.files) {
      parts.push(entry.files + ' 个文件');
    }
    if (entry.game_version) {
      parts.push('MC ' + entry.game_version);
    }
    meta.textContent = parts.join(' · ');
    card.appendChild(meta);

    if (entry.note) {
      var note = document.createElement('div');
      note.className = 'backup-note';
      note.textContent = entry.note;
      card.appendChild(note);
    }
    if (entry.broken) {
      var broken = document.createElement('div');
      broken.className = 'backup-broken';
      broken.textContent = '无法读取元数据：' + entry.broken;
      card.appendChild(broken);
    }

    var actions = document.createElement('div');
    actions.className = 'backup-actions';
    if (!entry.broken) {
      actionButton(actions, '回档到此', 'primary', function () {
        restoreBackup(entry);
      });
    }
    actionButton(actions, '下载', 'ghost', function () {
      downloadBackup(entry);
    });
    actionButton(actions, '删除', 'danger', function () {
      removeBackup(entry);
    });
    card.appendChild(actions);
    return card;
  }

  async function createBackup() {
    var button = $('backups-create');
    if (button.disabled) {
      return;
    }
    button.disabled = true;
    try {
      await api('POST', backupsRoot(), {
        name: $('backup-name').value,
        mode: $('backup-mode').value,
        note: $('backup-note-input').value,
        keep_running: $('backup-keep-running').checked
      });
      $('backup-log').textContent = '';
      $('backup-step').textContent = '准备中';
      $('backup-percent').textContent = '0%';
      $('backup-progress-bar').style.width = '0%';
      show($('backup-progress-box'));
      startBackupPolling();
    } catch (error) {
      toast('创建备份失败：' + error.message, true);
    } finally {
      button.disabled = false;
    }
  }

  async function restoreBackup(entry) {
    var ok = await confirmBox(
      '回档到「' + (entry.name || entry.id) + '」？',
      '当前世界会被这份备份覆盖。系统会先自动备份一次当前存档（回错了还能回来），'
        + '运行中的服务器会先停服、完成后再启动。',
      true
    );
    if (!ok) {
      return;
    }
    try {
      await api('POST', backupsRoot() + '/' + encodeURIComponent(entry.id) + '/restore', {
        safety_backup: true,
        keep_running: $('backup-keep-running').checked
      });
      $('backup-log').textContent = '';
      show($('backup-progress-box'));
      startBackupPolling();
    } catch (error) {
      toast('回档失败：' + error.message, true);
    }
  }

  async function removeBackup(entry) {
    var ok = await confirmBox(
      '删除备份',
      '删除「' + (entry.name || entry.id) + '」？如果这是唯一一份，删掉就找不回来了。',
      true
    );
    if (!ok) {
      return;
    }
    try {
      await api('DELETE', backupsRoot() + '/' + encodeURIComponent(entry.id));
      toast('已删除备份');
      await loadBackups();
    } catch (error) {
      toast('删除失败：' + error.message, true);
    }
  }

  function downloadBackup(entry) {
    var link = document.createElement('a');
    link.href = backupsRoot() + '/' + encodeURIComponent(entry.id) + '/download?ui=1';
    link.download = entry.id + '.zip';
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
  }

  function startBackupPolling() {
    if (backupsState.timer) {
      return;
    }
    show($('backup-progress-box'));
    backupsState.timer = setInterval(function () {
      pollBackup();
    }, 1200);
    pollBackup();
  }

  function stopBackupPolling() {
    if (backupsState.timer) {
      clearInterval(backupsState.timer);
      backupsState.timer = null;
    }
    backupsState.polling = false;
  }

  async function pollBackup() {
    if (backupsState.polling || !backupsState.id) {
      return;
    }
    backupsState.polling = true;
    try {
      var data = await api('GET', backupsRoot() + '/status');
      var job = data.job;
      if (!job) {
        stopBackupPolling();
        return;
      }
      renderBackupJob(job);
      if (job.state !== 'running') {
        stopBackupPolling();
        if (job.state === 'error') {
          toast((job.kind === 'restore' ? '回档' : '备份') + '失败：' + job.error, true);
        } else {
          toast(job.kind === 'restore' ? '回档完成' : '备份完成');
        }
        await loadBackups();
        if (job.kind === 'restore') {
          loadStatus();
        }
      }
    } catch (error) {
      // 轮询遇到网络抖动就静默重试，避免刷屏。
    } finally {
      backupsState.polling = false;
    }
  }

  function renderBackupJob(job) {
    var percent = Math.max(0, Math.min(100, job.progress || 0));
    $('backup-step').textContent = job.step || '处理中';
    $('backup-percent').textContent = percent + '%';
    $('backup-progress-bar').style.width = percent + '%';
    var log = $('backup-log');
    log.textContent = (job.logs || []).join('\n');
    log.scrollTop = log.scrollHeight;
  }

  /* ---------------- 0.5.6：内网穿透（内置 natfrp frpc） ---------------- */

  /* 说明类文本统一入口：短的直接显示，长的折成 <details>，
     避免在手机上一条说明就把整屏吃掉（用户反馈的核心问题）。 */
  function fillNote(el, text) {
    if (!el) {
      return;
    }
    var content = String(text == null ? '' : text);
    el.textContent = '';
    if (content.length <= 150) {
      el.textContent = content;
      return;
    }
    var details = document.createElement('details');
    details.className = 'note-fold';
    var summary = document.createElement('summary');
    var firstLine = content.split('\n')[0];
    if (firstLine.length > 24) {
      firstLine = firstLine.slice(0, 24) + '…';
    }
    summary.textContent = firstLine + '（点击展开，共 ' + content.length + ' 字）';
    details.appendChild(summary);
    var body = document.createElement('div');
    body.className = 'note-body';
    body.textContent = content;
    details.appendChild(body);
    el.appendChild(details);
  }

  function fmtUptime(seconds) {
    var total = Math.max(0, Math.floor(Number(seconds) || 0));
    var hours = Math.floor(total / 3600);
    var minutes = Math.floor((total % 3600) / 60);
    if (hours > 0) {
      return hours + ' 小时 ' + minutes + ' 分';
    }
    if (minutes > 0) {
      return minutes + ' 分 ' + (total % 60) + ' 秒';
    }
    return total + ' 秒';
  }

  /* ================= 0.6.1 内网穿透：隧道 / 日志 / 设置 ================= */

  var tunnelTab = 'tunnels';
  var tunnelLast = {};
  var tunnelLines = [];
  var tunnelSeq = 0;
  var tunnelTimer = null;
  var remoteData = { user: {}, tunnels: [], nodes: [] };
  var remoteLoaded = false;
  var tunnelNotified = false;

  function bindTunnelTabs() {
    Array.prototype.forEach.call(document.querySelectorAll('.tp-tab'), function (btn) {
      btn.onclick = function () {
        switchTunnelTab(btn.getAttribute('data-tp'));
      };
    });
    $('tunnel-log-clear').onclick = function () {
      tunnelLines = [];
      renderTunnelLog();
    };
  }

  function bindTunnelSettings() {
    $('tunnel-row-logout').onclick = logoutTunnel;
    $('tunnel-row-refresh').onclick = function () {
      loadRemote();
    };
    $('tunnel-row-theme').onclick = function () {
      cycleTheme();
      syncTunnelSettings();
    };
    $('tunnel-row-battery').onclick = requestBattery;
    $('tunnel-row-update').onclick = openReleasePage;
    $('tunnel-only-used').onchange = renderNodePicker;
    var notify = $('tunnel-notify');
    notify.checked = localStorage.getItem('tunnel-notify') !== '0';
    notify.onchange = function () {
      localStorage.setItem('tunnel-notify', notify.checked ? '1' : '0');
    };
  }

  // 0.9.7：隧道、日志、设置合并成一页，不再分页签。
  function switchTunnelTab() {
    tunnelTab = 'all';
    Array.prototype.forEach.call(document.querySelectorAll('.tp-tab'), function (btn) {
      btn.classList.remove('on');
    });
    ['tunnels', 'log', 'set'].forEach(function (key) {
      var pane = $('tp-' + key);
      if (pane) {
        pane.classList.remove('hidden');
      }
    });
    renderTunnelLog();
    syncTunnelSettings();
  }

  function syncTunnelSettings() {
    var mode = document.documentElement.getAttribute('data-theme-mode') || 'system';
    $('tunnel-theme-hint').textContent =
      mode === 'dark' ? '已开启' : (mode === 'light' ? '已关闭' : '跟随系统');
  }

  /* 1.0.4：QQ 官方机器人引导页 —— 引擎在手机 App 内运行，浏览器只做创建与入群引导。 */
  function openQqBotPage() {
    closeConsole();
    hideAllDrawers($('qqbot'));
    show($('qqbot'));
    setActiveNav('qqbot');
    qqCfgFilled = false;
    refreshQqStatus();
    if (qqStatusTimer) { clearInterval(qqStatusTimer); }
    qqStatusTimer = setInterval(function () {
      if ($('qqbot') && !$('qqbot').classList.contains('hidden')) { refreshQqStatus(); }
    }, 2500);
    var nav = $('mobile-nav');
    if (nav) {
      Array.prototype.forEach.call(nav.querySelectorAll('.mnav'), function (button) {
        button.classList.toggle('on', button.getAttribute('data-mnav') === 'qqbot');
      });
    }
  }

  var qqStatusTimer = null;
  var qqCfgFilled = false;
  var qqLastAppId = '';

  async function qqAction(action, payload) {
    try {
      await api('POST', '/api/qqbot/command', { action: action, payload: payload || {} });
      setTimeout(refreshQqStatus, 1800);
    } catch (error) {
      toast('操作失败：' + error.message, true);
    }
  }

  async function refreshQqStatus() {
    if (!$('qqctl-state')) { return; }
    try {
      var s = await api('GET', '/api/qqbot/status');
      if (!s) { return; }
      $('qqctl-state').textContent = (s.running ? '● 已连接' : '○ ' + (s.state || '未启动'))
        + ' · ' + (s.detail || '')
        + '　收 ' + (s.received || 0) + ' / 回 ' + (s.replied || 0) + ' / 错 ' + (s.errors || 0);
      $('qqctl-logs').textContent = (s.logs && s.logs.length) ? s.logs.slice(-100).join('\n') : '暂无日志';
      if (s.queryResult) { $('qqctl-result').textContent = s.queryResult; }
      if (s.llmTestResult) { $('qqctl-llmtest').textContent = s.llmTestResult; }
      qqApplyLocked(!!s.locked);
      if ($('qqbind-status')) {
        $('qqbind-status').textContent = s.bindStatus || '未创建';
        $('qqbind-result').textContent = s.bindResult || '未绑定';
        var wrap = $('qqbind-qr-wrap');
        if (s.bindQr) {
          $('qqbind-qr').src = s.bindQr;
          wrap.classList.remove('hidden');
        } else {
          wrap.classList.add('hidden');
        }
      }
      var c = s.config || {};
      if (!qqCfgFilled) {
        $('qqctl-appid').value = c.appId || '';
        $('qqctl-provider').value = c.provider || 'DeepSeek';
        $('qqctl-model').value = c.model || '';
        $('qqctl-apibase').value = c.apiBase || '';
        $('qqctl-prompt').value = c.systemPrompt || '你是MC Node 面板助手。手机功能与面板功能同步';
        $('qqctl-rounds').value = (c.memoryRounds == null ? 6 : c.memoryRounds);
        $('qqctl-autostart').checked = !!c.autoStart;
        if ($('qqctl-admins')) { $('qqctl-admins').value = c.adminOpenIds || ''; }
        if ($('qqctl-blacklist')) { $('qqctl-blacklist').value = c.blacklistIds || ''; }
        if ($('qqctl-whitelist')) { $('qqctl-whitelist').value = c.whitelistIds || ''; }
        if ($('qqctl-wl-enable')) { $('qqctl-wl-enable').checked = !!c.whitelistEnabled; }
        if ($('qqctl-admin-bypass-group')) { $('qqctl-admin-bypass-group').checked = c.adminsBypassGroupWhitelist !== false; }
        if ($('qqctl-admin-bypass-private')) { $('qqctl-admin-bypass-private').checked = c.adminsBypassPrivateWhitelist !== false; }
        qqLastAppId = c.appId || '';
        qqCfgFilled = true;
      } else {
        // 面板扫码回填后同步 AppID，但不要覆盖用户正在输入的内容。
        var savedAppId = c.appId || '';
        if (savedAppId !== qqLastAppId && document.activeElement !== $('qqctl-appid')) {
          $('qqctl-appid').value = savedAppId;
          qqLastAppId = savedAppId;
        }
      }
      // 1.1.2：访问控制双端同步——App 端改动后浏览器自动刷新（不覆盖正在输入的字段）。
      var aclIds = ['qqctl-admins', 'qqctl-blacklist', 'qqctl-whitelist'];
      aclIds.forEach(function (id) {
        var el = $(id);
        if (!el || document.activeElement === el) { return; }
        var key = id === 'qqctl-admins' ? 'adminOpenIds'
          : (id === 'qqctl-blacklist' ? 'blacklistIds' : 'whitelistIds');
        var val = c[key] || '';
        if (el.value !== val) { el.value = val; }
      });
      [['qqctl-wl-enable', 'whitelistEnabled', false],
       ['qqctl-admin-bypass-group', 'adminsBypassGroupWhitelist', true],
       ['qqctl-admin-bypass-private', 'adminsBypassPrivateWhitelist', true]].forEach(function (pair) {
        var el = $(pair[0]);
        if (!el) { return; }
        var val = c[pair[1]] === undefined ? pair[2] : !!c[pair[1]];
        if (el.checked !== val) { el.checked = val; }
      });
      if (c.hasAppSecret) { $('qqctl-secret').placeholder = '已配置，留空不修改'; }
      if (c.hasApiKey) { $('qqctl-apikey').placeholder = '已配置，留空不修改'; }
    } catch (error) {
      $('qqctl-state').textContent = '状态读取失败：' + error.message;
    }
  }

  function qqApplyLocked(locked) {
    if (!$('qqctl-lock')) { return; }
    $('qqctl-lock').textContent = locked ? '已锁定' : '未锁定';
    $('qqctl-lock').className = locked ? 'node-tag used' : 'node-tag';
    // 1.1.2：锁定只限制机器人凭证；大模型与访问控制独立保存，不受影响。
    ['qqctl-appid', 'qqctl-secret', 'qqctl-autostart',
     'qqctl-save-creds', 'qqctl-save-creds-restart'].forEach(function (id) {
      var el = $(id);
      if (el) { el.disabled = !!locked; }
    });
  }

  function qqCollectCredentials() {
    var payload = {
      appId: $('qqctl-appid').value.trim(),
      autoStart: !!$('qqctl-autostart').checked
    };
    if ($('qqctl-secret').value) { payload.appSecret = $('qqctl-secret').value; }
    return payload;
  }

  function qqCollectLlm() {
    var payload = {
      provider: $('qqctl-provider').value,
      apiBase: $('qqctl-apibase').value.trim(),
      model: $('qqctl-model').value.trim(),
      systemPrompt: $('qqctl-prompt').value.trim() || '你是MC Node 面板助手。手机功能与面板功能同步',
      memoryRounds: parseInt($('qqctl-rounds').value, 10) || 0
    };
    if ($('qqctl-apikey').value) { payload.apiKey = $('qqctl-apikey').value; }
    return payload;
  }

  function qqSaveCredentials(restart) {
    var payload = qqCollectCredentials();
    payload.restart = !!restart;
    qqAction('save_credentials', payload);
    if (payload.appSecret) { $('qqctl-secret').value = ''; }
    toast(restart ? '凭证已保存，正在重连…' : '凭证已保存');
  }

  function qqSaveLlm() {
    var payload = qqCollectLlm();
    qqAction('save_llm', payload);
    if (payload.apiKey) { $('qqctl-apikey').value = ''; }
    toast('大模型配置已保存');
  }

  function qqCollectAcl() {
    return {
      adminOpenIds: $('qqctl-admins') ? $('qqctl-admins').value.trim() : '',
      blacklistIds: $('qqctl-blacklist') ? $('qqctl-blacklist').value.trim() : '',
      whitelistIds: $('qqctl-whitelist') ? $('qqctl-whitelist').value.trim() : '',
      whitelistEnabled: !!($('qqctl-wl-enable') && $('qqctl-wl-enable').checked),
      adminsBypassGroupWhitelist: !$('qqctl-admin-bypass-group') || !!$('qqctl-admin-bypass-group').checked,
      adminsBypassPrivateWhitelist: !$('qqctl-admin-bypass-private') || !!$('qqctl-admin-bypass-private').checked
    };
  }

  function qqSaveAcl() {
    qqAction('save_acl', qqCollectAcl());
    toast('访问控制已保存');
  }

  function bindQqBot() {
    if (!$('qqbot')) { return; }
    $('qqbot-close').onclick = function () {
      if (qqStatusTimer) { clearInterval(qqStatusTimer); qqStatusTimer = null; }
      hide($('qqbot'));
      setActiveNav('back');
    };
    $('qqbot-open-console').onclick = function () {
      window.open('https://q.qq.com/', '_blank', 'noopener');
    };
    $('qqbot-open-docs').onclick = function () {
      window.open('https://bot.q.qq.com/wiki/develop/api-v2/', '_blank', 'noopener');
    };
    if (!$('qqctl-start')) { return; }
    $('qqctl-start').onclick = function () { qqAction('start'); toast('启动命令已下发'); };
    $('qqctl-stop').onclick = function () { qqAction('stop'); toast('停止命令已下发'); };
    $('qqctl-refresh').onclick = refreshQqStatus;
    $('qqctl-clearlogs').onclick = function () { qqAction('clear_logs'); };
    if ($('qqctl-help')) {
      $('qqctl-help').onclick = function () {
        $('qqctl-result').textContent = '获取中…';
        qqAction('query', { command: '/help' });
      };
    }
    $('qqctl-run').onclick = function () {
      var command = $('qqctl-cmd').value.trim();
      if (!command) { toast('请输入指令', true); return; }
      $('qqctl-result').textContent = '执行中…';
      qqAction('query', { command: command });
    };
    if ($('qqbind-start')) {
      $('qqbind-start').onclick = function () { qqAction('bind_create'); };
      $('qqbind-refresh').onclick = function () { qqAction('bind_create'); };
      $('qqbind-cancel').onclick = function () { qqAction('bind_cancel'); };
      $('qqbind-unlock').onclick = function () { qqAction('unlock_bot'); toast('解锁命令已下发'); };
    }
    $('qqctl-test').onclick = function () {
      $('qqctl-llmtest').textContent = '测试中…';
      qqAction('test_llm', qqCollectLlm());
    };
    $('qqctl-save-creds').onclick = function () { qqSaveCredentials(false); };
    $('qqctl-save-creds-restart').onclick = function () { qqSaveCredentials(true); };
    $('qqctl-save-llm').onclick = function () { qqSaveLlm(); };
    if ($('qqctl-save-acl')) { $('qqctl-save-acl').onclick = qqSaveAcl; }
    if ($('qqctl-add-admin')) {
      $('qqctl-add-admin').onclick = function () {
        var raw = $('qqctl-admins') ? $('qqctl-admins').value.trim() : '';
        if (!raw) { toast('请先填入会话 ID'); return; }
        qqAction('add_admin', { openId: raw });
        toast('已下发添加管理员命令');
      };
    }
  }

  function openTunnelPage() {
    // 0.9.2：打开穿透页就把账号域名自动填进「访问域名」。
    if ($('tunnel-new-remote') && !$('tunnel-new-remote').value) {
      fillTunnelDomain(false);
    }
    // 0.9.3：左侧导航第三个入口「隧道」，点开就是整页隧道管理。
    closeConsole();
    hideAllDrawers($('tunnel'));
    document.body.classList.add('tunnel-open');
    $('tunnel').classList.add('tunnel-inline');
    openTunnel();
    setActiveNav('tunnel');
  }

  function openTunnel() {
    show($('tunnel'));
    tunnelSeq = 0;
    tunnelLines = [];
    tunnelNotified = false;
    $('tunnel-log').textContent = '等待日志…';
    switchTunnelTab('tunnels');
    syncTunnelSettings();
    loadTunnel();
    if (!remoteLoaded) {
      loadRemote();
    }
    if (tunnelTimer) {
      window.clearInterval(tunnelTimer);
    }
    tunnelTimer = window.setInterval(loadTunnelLog, 2000);
  }

  function closeTunnel() {
    hide($('tunnel'));
    if ($('tunnel').classList.contains('tunnel-inline')) {
      $('tunnel').classList.remove('tunnel-inline');
      document.body.classList.remove('tunnel-open');
      setActiveNav('back');
      // 左侧导航同步回到「首页」，别让「隧道」一直亮着。
      var nav = $('mobile-nav');
      if (nav) {
        Array.prototype.forEach.call(nav.querySelectorAll('.mnav'), function (button) {
          button.classList.toggle('on', button.getAttribute('data-mnav') === 'home');
        });
      }
    }
    if (tunnelTimer) {
      window.clearInterval(tunnelTimer);
      tunnelTimer = null;
    }
  }

  async function loadTunnel() {
    try {
      renderTunnel(await api('GET', '/api/tunnel'));
    } catch (error) {
      toast('读取穿透状态失败：' + error.message, true);
    }
  }

  function renderTunnel(data) {
    data = data || {};
    tunnelLast = data;
    var running = !!data.running;
    var statusText = running
      ? (data.connected ? '运行中 · 已连接' : '运行中 · 连接中')
      : (data.configured ? '已配置 · 未启动' : '未配置');
    $('tunnel-crumb').textContent = statusText;

    // 密钥永不回显：只给掩码，留空表示不修改
    var ids = data.ids || (data.tunnel ? String(data.tunnel).split(',') : []);
    $('tunnel-ids-hint').textContent = ids.length
      ? ('已从账号读取 ' + ids.length + ' 条隧道：' + ids.join(', ') + '。在「隧道」页用开关选择要启用的即可。')
      : (data.has_token ? '账号下还没有隧道，展开「隧道」页的「新建 TCP 隧道」建一条。' : '不用填隧道 ID：保存访问密钥后会自动读取账号下的全部隧道。');
    $('tunnel-autostart').checked = !!data.autostart;
    $('tunnel-token').placeholder = data.has_token
      ? '已保存 ' + (data.token_hint || '') + '，留空则不修改'
      : 'natfrp 控制台 → 用户信息 → 访问密钥';
    $('tunnel-hint').textContent = data.configured ? '' : '填好密钥和隧道 ID 后点「保存配置」';

    var rows = [];
    if (running) {
      rows.push('● 运行中 · pid ' + data.pid + ' · 已运行 ' + fmtUptime(data.uptime));
    } else {
      rows.push('○ 未运行');
    }
    var addresses = (data.addresses && data.addresses.length)
      ? data.addresses : (data.address ? [data.address] : []);
    addresses.forEach(function (addr, index) {
      rows.push((addresses.length > 1 ? '公网地址 ' + (index + 1) + ' ' : '公网地址 ') + addr);
    });
    window.__mcnodeAddresses = addresses;
    if (data.last_exit && data.last_exit.text) {
      rows.push('上次：' + data.last_exit.text);
    }
    if (data.binary && !data.binary.found) {
      rows.push('⚠ 找不到 frpc 二进制，请重装 App');
    }
    $('tunnel-status').textContent = rows.join('\n');
    $('tunnel-status').classList.toggle('on', running);

    $('tunnel-start').disabled = !data.configured || running;
    $('tunnel-stop').disabled = !running;

    renderTunnelCards();
    renderTunnelPorts(data.ports || []);
    renderAccount();

    // 0.6.1：连接成功发系统通知（对应官方 App 的「隧道启动成功通知」）
    if (running && data.connected && !tunnelNotified) {
      tunnelNotified = true;
      notifyTunnelReady(data.address);
    }
    if (!running) {
      tunnelNotified = false;
    }
  }

  /** 按端口把 frpc 日志里的「域名:端口」匹配到具体隧道，域名优先于纯 IP。 */
  function tunnelPublicAddress(item) {
    var list = (tunnelLast.addresses && tunnelLast.addresses.length)
      ? tunnelLast.addresses : (tunnelLast.address ? [tunnelLast.address] : []);
    var remote = ((item && item.remote) || '').trim();
    // remote 是樱花 API 返回的纯端口（如 49659）；兼容「域名:端口」写法。
    var port = remote.indexOf(':') >= 0 ? remote.split(':').pop() : remote;
    if (port) {
      function addrPort(addr) { var p = addr.lastIndexOf(':'); return p >= 0 ? addr.slice(p + 1) : ''; }
      function isIp(host) { return /^\d{1,3}(\.\d{1,3}){3}$/.test(host); }
      var matched = list.filter(function (addr) { return addrPort(addr) === port; });
      var domain = matched.filter(function (addr) {
        return !isIp(addr.slice(0, addr.lastIndexOf(':')));
      });
      if (domain.length) { return domain[0]; }
      if (matched.length) { return matched[0]; }
    }
    return remote || list[0] || '';
  }

  /** 复制到剪贴板，带旧浏览器回退。 */
  function copyTunnelAddress(text, button) {
    text = String(text || '');
    if (!text) {
      toast('这条隧道还没有公网地址', true);
      return;
    }
    function done() {
      toast('已复制 ' + text);
      if (button) {
        var old = button.textContent;
        button.textContent = '已复制';
        window.setTimeout(function () { button.textContent = old; }, 1500);
      }
    }
    function fallback() {
      var input = document.createElement('textarea');
      input.value = text;
      input.style.position = 'fixed';
      input.style.opacity = '0';
      document.body.appendChild(input);
      input.select();
      try { document.execCommand('copy'); done(); } catch (e) { toast('复制失败：' + e.message, true); }
      document.body.removeChild(input);
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done).catch(fallback);
    } else {
      fallback();
    }
  }

  function renderTunnelCards() {
    var box = $('tunnel-cards');
    if (!box) {
      return;
    }
    box.innerHTML = '';
    var enabled = (tunnelLast.enabled || []).map(String);
    var ids = (tunnelLast.ids || []).map(String);
    var cards = (remoteData.tunnels || []).slice();
    ids.forEach(function (id) {
      var exists = cards.some(function (item) {
        return String(item.id) === id;
      });
      if (!exists) {
        cards.push({ id: Number(id), name: '隧道 #' + id });
      }
    });
    if (!cards.length) {
      var empty = document.createElement('div');
      empty.className = 'muted';
      empty.textContent = tunnelLast.has_token
        ? '还没有隧道，展开下面「新建 TCP 隧道」建一条'
        : '先在「设置」里填访问密钥并保存，这里会列出你的隧道';
      box.appendChild(empty);
      return;
    }
    cards.forEach(function (item) {
      var id = String(item.id);
      var on = enabled.indexOf(id) >= 0;
      var card = document.createElement('div');
      card.className = 'tunnel-card' + (on ? ' on' : '');

      var head = document.createElement('div');
      head.className = 'tc-head';
      var name = document.createElement('div');
      name.className = 'tc-name';
      name.textContent = item.name || ('隧道 #' + id);
      var label = document.createElement('label');
      label.className = 'switch';
      var input = document.createElement('input');
      input.type = 'checkbox';
      input.checked = on;
      input.disabled = !tunnelLast.has_token;
      var track = document.createElement('span');
      track.className = 'switch-track';
      input.onchange = function () {
        toggleTunnel(id, input.checked, input);
      };
      label.appendChild(input);
      label.appendChild(track);
      head.appendChild(name);
      head.appendChild(label);
      card.appendChild(head);

      if (item.note) {
        var note = document.createElement('div');
        note.className = 'tc-note';
        note.textContent = item.note;
        card.appendChild(note);
      }
      var meta = document.createElement('div');
      meta.className = 'tc-meta';
      meta.textContent = nodeName(item.node) + (item.online ? ' · 在线' : '');
      card.appendChild(meta);

      var addr = document.createElement('div');
      addr.className = 'tc-addr';
      addr.textContent = (item.remote || '—') + ' → '
        + (item.local_ip || '127.0.0.1') + ':' + (item.local_port || '—');
      card.appendChild(addr);

      var foot = document.createElement('div');
      foot.className = 'tc-foot';
      var left = document.createElement('div');
      left.className = 'tc-foot-left';
      var tag = document.createElement('span');
      tag.className = 'tc-tag' + (on ? ' live' : '');
      tag.textContent = (item.type || 'tcp').toUpperCase();
      var hint = document.createElement('span');
      hint.className = 'muted';
      hint.textContent = on ? '已启用' : '已停用';
      left.appendChild(tag);
      left.appendChild(hint);
      var copy = document.createElement('button');
      copy.type = 'button';
      copy.className = 'ghost tc-copy';
      copy.textContent = '复制地址';
      copy.title = '复制这条隧道的公网访问地址';
      copy.onclick = function () { copyTunnelAddress(tunnelPublicAddress(item), copy); };
      foot.appendChild(copy);

      var del = document.createElement('button');
      del.type = 'button';
      del.className = 'ghost tc-del';
      del.textContent = '删除';
      del.title = '在 natfrp 账号上删除这条隧道';
      del.onclick = function () {
        deleteTunnel(id, item.name || ('隧道 #' + id));
      };
      foot.appendChild(left);
      foot.appendChild(del);
      card.appendChild(foot);
      box.appendChild(card);
    });
  }

  function nodeName(id) {
    var nodes = remoteData.nodes || [];
    for (var i = 0; i < nodes.length; i++) {
      if (String(nodes[i].id) === String(id)) {
        return nodes[i].name
          + (nodes[i].mainland ? ' · 国内' : '')
          + ((nodes[i].flag && (nodes[i].flag & 2048)) ? ' · 多线' : '');
      }
    }
    return id ? ('节点 #' + id) : '节点未知';
  }

  function renderTunnelPorts(ports) {
    var box = $('tunnel-ports');
    if (!box) {
      return;
    }
    box.innerHTML = '';
    if (!ports.length) {
      return;
    }
    var head = document.createElement('div');
    head.className = 'muted';
    head.textContent = 'natfrp 隧道里「本地地址」填 127.0.0.1，「本地端口」对照：';
    box.appendChild(head);
    ports.forEach(function (row) {
      var chip = document.createElement('span');
      chip.className = 'tunnel-port';
      chip.textContent = row.name + ' · ' + row.port;
      box.appendChild(chip);
    });
  }

  function renderAccount() {
    var box = $('tunnel-account');
    if (!box) {
      return;
    }
    box.innerHTML = '';
    var user = remoteData.user || {};
    var line = document.createElement('div');
    line.className = 'ta-line';
    var strong = document.createElement('strong');
    strong.textContent = user.name ? ('#' + (user.id || '') + ' ' + user.name) : '未登录';
    line.appendChild(strong);
    if (user.name) {
      var badge = document.createElement('span');
      badge.className = 'ta-badge';
      badge.textContent = user.realname ? '已实名' : '未实名';
      line.appendChild(badge);
    }
    box.appendChild(line);
    var sub = document.createElement('div');
    sub.className = 'ta-sub muted';
    sub.textContent = user.name
      ? ((user.group || '普通用户') + ' · 今日 ' + fmtBytes(user.traffic_today)
        + ' · 剩余 ' + fmtBytes(user.traffic_left)
        + (user.tunnel_quota ? ' · 隧道上限 ' + user.tunnel_quota : ''))
      : '在下面填访问密钥并保存，即可自动登录';
    box.appendChild(sub);
  }

  async function toggleTunnel(id, on, input) {
    if (input) {
      input.disabled = true;
    }
    try {
      var data = await api('POST', '/api/tunnel/toggle', { id: id, on: on });
      toast(data.note || (on ? '已启用' : '已停用'));
      await loadTunnel();
      loadTunnelLog();
    } catch (error) {
      toast(error.message, true);
      if (input) {
        input.checked = !on;
      }
      await loadTunnel();
    } finally {
      if (input) {
        input.disabled = false;
      }
    }
  }

  async function deleteTunnel(id, name) {
    var ok = window.confirm(
      '删除隧道「' + name + '」？\n\n会在 natfrp 账号上真正删除，删除后隧道 ID 作废、无法恢复。'
    );
    if (!ok) {
      return;
    }
    try {
      var data = await api('POST', '/api/tunnel/remote/delete', { id: String(id) });
      toast(data.note || '已删除');
      await loadTunnel();
      loadRemote();
    } catch (error) {
      toast(error.message, true);
    }
  }

  /* ---------------- 日志 ---------------- */

  function fmtClock(secs) {
    if (!secs) {
      return '';
    }
    var d = new Date(secs * 1000);
    var pad = function (n) {
      return (n < 10 ? '0' : '') + n;
    };
    return pad(d.getHours()) + ':' + pad(d.getMinutes()) + ':' + pad(d.getSeconds());
  }

  function lineNode(line) {
    var row = document.createElement('div');
    row.className = 'lv-' + (line.level || 'I');
    var ts = document.createElement('span');
    ts.className = 'ts';
    ts.textContent = (line.ts ? line.ts + ' ' : '') + (line.level || 'I') + ' ';
    row.appendChild(ts);
    var body = document.createElement('span');
    body.textContent = line.text;
    row.appendChild(body);
    return row;
  }

  function renderTunnelLog() {
    var pre = $('tunnel-log');
    if (!pre) {
      return;
    }
    pre.textContent = '';
    if (!tunnelLines.length) {
      pre.textContent = '还没有日志。打开某条隧道的开关后，这里会显示 frpc 的连接过程。';
    } else {
      tunnelLines.forEach(function (line) {
        pre.appendChild(lineNode(line));
      });
    }
    $('tunnel-log-count').textContent = tunnelLines.length ? (tunnelLines.length + ' 行') : '';
    pre.scrollTop = pre.scrollHeight;
  }

  function appendTunnelLine(row) {
    var text = (row && row.text) || (typeof row === 'string' ? row : '');
    if (!text) {
      return;
    }
    var line = {
      ts: row && row.ts ? fmtClock(row.ts) : '',
      level: (row && row.level) || 'I',
      text: text
    };
    if (row && row.seq) {
      tunnelSeq = Math.max(tunnelSeq, row.seq);
    }
    tunnelLines.push(line);
    // 0.9.2：日志窗口固定高度，数据侧按字符数自动清理（60000 字符 / 600 行双上限）。
    var totalChars = 0;
    for (var index = tunnelLines.length - 1; index >= 0; index -= 1) {
      totalChars += (tunnelLines[index].text || '').length + 24;
      if (totalChars > 60000) {
        tunnelLines = tunnelLines.slice(index + 1);
        break;
      }
    }
    if (tunnelLines.length > 600) {
      tunnelLines = tunnelLines.slice(tunnelLines.length - 600);
    }
    if (tunnelTab === 'log') {
      var pre = $('tunnel-log');
      if (pre && tunnelLines.length > 1) {
        pre.appendChild(lineNode(line));
        $('tunnel-log-count').textContent = tunnelLines.length + ' 行';
        if ($('tunnel-log-follow').checked) {
          pre.scrollTop = pre.scrollHeight;
        }
      } else {
        renderTunnelLog();
      }
    }
  }

  async function loadTunnelLog() {
    try {
      var data = await api('GET', '/api/tunnel/log?since=' + tunnelSeq);
      (data.lines || []).forEach(appendTunnelLine);
      if (data.seq) {
        tunnelSeq = data.seq;
      }
      if (data.address && !tunnelLast.address) {
        loadTunnel();
      }
    } catch (error) {
      /* 轮询失败静默处理，下一次再试 */
    }
  }

  /* ---------------- 设置 ---------------- */

  async function saveTunnel() {
    // 只需访问密钥：隧道 ID 由账号接口自动读取，不再手填。
    var payload = {
      autostart: $('tunnel-autostart').checked
    };
    var token = $('tunnel-token').value.trim();
    if (token) {
      payload.token = token;
    }
    if ($('tunnel-clear').checked) {
      payload.clear_token = true;
    }
    try {
      var data = await api('POST', '/api/tunnel/config', payload);
      $('tunnel-token').value = '';
      $('tunnel-clear').checked = false;
      if (data.sync_error) {
        toast('密钥已保存，但读取隧道失败：' + data.sync_error, true);
      } else {
        toast(data.configured
          ? '已登录，读到 ' + (data.ids || []).length + ' 条隧道'
          : '密钥已保存，但账号下还没有隧道');
      }
      loadTunnel();
      // 存好密钥就等于「登录」过，直接读出账号与隧道，之后每次打开都自动登录。
      if (data.has_token) {
        loadRemote();
      }
    } catch (error) {
      toast(error.message, true);
    }
  }

  async function logoutTunnel() {
    if (!window.confirm('清空本机保存的访问密钥？之后需要重新粘贴密钥才能登录。')) {
      return;
    }
    try {
      await api('POST', '/api/tunnel/config', { clear_token: true });
      remoteData = { user: {}, tunnels: [], nodes: [] };
      remoteLoaded = false;
      $('tunnel-token').value = '';
      toast('已退出登录');
      await loadTunnel();
      renderAccount();
      renderTunnelCards();
    } catch (error) {
      toast(error.message, true);
    }
  }

  function requestBattery() {
    var host = window.MCNodeHost;
    if (host && host.requestIgnoreBattery) {
      host.requestIgnoreBattery();
      toast('已打开系统的电池优化设置');
    } else {
      toast('当前版本不支持直接跳转，请在系统设置 → 应用 → 电池 里关闭优化', true);
    }
  }

  function openReleasePage() {
    var url = 'https://github.com/QIU-SHIQI/MCNodePanel/releases/latest';
    var host = window.MCNodeHost;
    if (host && host.openUrl) {
      host.openUrl(url);
    } else {
      window.open(url, '_blank');
    }
  }

  function notifyTunnelReady(address) {
    if (localStorage.getItem('tunnel-notify') === '0') {
      return;
    }
    var host = window.MCNodeHost;
    if (!host || !host.notify) {
      return;
    }
    try {
      host.notify('内网穿透已连接', address ? ('公网地址 ' + address) : '隧道已启动，公网可以连了');
    } catch (error) {
      /* 通知失败不影响主流程 */
    }
  }

  /* ---------------- natfrp 账号 / 隧道 / 节点 ---------------- */

  async function loadRemote() {
    var hint = $('tunnel-remote-hint');
    hint.textContent = '读取中…';
    try {
      var data = await api('GET', '/api/tunnel/remote');
      remoteLoaded = true;
      remoteData = {
        user: (data && data.user) || {},
        tunnels: (data && data.tunnels) || [],
        nodes: (data && data.nodes) || []
      };
      renderRemote(data);
    } catch (error) {
      hint.textContent = error.message;
    }
  }

  function renderRemote(data) {
    data = data || {};
    var user = data.user || {};
    var hint = $('tunnel-remote-hint');
    if (data.error && !user.name) {
      hint.textContent = data.error;
    } else {
      hint.textContent = (user.name || '已登录')
        + (user.realname ? '' : ' · 未实名')
        + ' · 今日 ' + fmtBytes(user.traffic_today)
        + ' · 剩余 ' + fmtBytes(user.traffic_left)
        + (user.tunnel_quota ? ' · 隧道上限 ' + user.tunnel_quota : '');
    }
    renderAccount();
    renderTunnelCards();

    renderNodePicker();

    var ports = tunnelLast.ports || [];
    // 0.9.3：隧道名称不再自动填，留空让用户自己写。
    if (!$('tunnel-new-port').value && ports.length) {
      $('tunnel-new-port').value = ports[0].port;
    }
  }

  /* ---------------- 按 VIP 等级分栏选节点（0.6.4） ---------------- */

  // 0.9.6：只分普通 / 青铜 / 白银三档，更高 VIP 统一并入白银。
  var nodeTierNames = ['普通节点', '青铜节点', '白银节点'];
  var nodeTier = -1;
  var nodeTierTab = null;

  function tierGroup(vip) {
    var n = Number(vip) || 0;
    return n <= 0 ? 0 : (n === 1 ? 1 : 2);
  }
  function tierLabel(vip) {
    return nodeTierNames[tierGroup(vip)];
  }

  var nodeFilterMode = 'all';
  var nodeCollapsed = {};
  var tunnelDomainMode = 'auto';

  function updateNodeButton() {
    var btn = $('tunnel-node-btn');
    if (!btn) { return; }
    var id = String(($('tunnel-new-node') && $('tunnel-new-node').value) || '');
    var node = null;
    var list = (remoteData.nodes || []);
    for (var i = 0; i < list.length; i++) {
      if (String(list[i].id) === id) { node = list[i]; break; }
    }
    btn.textContent = node ? ('#' + node.id + ' ' + node.name) : '选择节点';
  }

  /** 0.9.6：官方风格的节点选择——搜索、筛选控件，按等级分组的卡片网格。 */
  function renderNodePicker() {
    var tabs = $('tunnel-node-tabs');
    var list = $('tunnel-node-list');
    if (!tabs || !list) { return; }
    tabs.style.display = 'none';
    tabs.innerHTML = '';

    var query = (($('tunnel-node-query') && $('tunnel-node-query').value) || '').trim().toLowerCase();
    var all = (remoteData.nodes || []).filter(function (node) {
      if (nodeFilterMode === 'used') { return !!node.in_use; }
      if (nodeFilterMode === 'public') { return !!node.public_game; }
      return node.allow_create;
    }).filter(function (node) {
      if (!query) { return true; }
      return (node.name || '').toLowerCase().indexOf(query) >= 0
        || String(node.id).indexOf(query) >= 0
        || (node.host || '').toLowerCase().indexOf(query) >= 0;
    });

    var groups = [];
    all.forEach(function (node) {
      var vip = tierGroup(node.vip);
      var g = null;
      for (var i = 0; i < groups.length; i++) { if (groups[i].vip === vip) { g = groups[i]; break; } }
      if (!g) { g = { vip: vip, nodes: [] }; groups.push(g); }
      g.nodes.push(node);
    });
    groups.sort(function (a, b) { return a.vip - b.vip; });

    list.innerHTML = '';
    if (!groups.length) {
      var empty = document.createElement('div');
      empty.className = 'node-pick-empty';
      empty.textContent = '没有符合条件的节点（可能需要先实名认证）';
      list.appendChild(empty);
      updateNodeButton();
      return;
    }
    var selected = String(($('tunnel-new-node') && $('tunnel-new-node').value) || '');
    groups.forEach(function (g) {
      var head = document.createElement('div');
      head.className = 'node-group-head';
      var open = !nodeCollapsed[g.vip];
      head.innerHTML = '<span class="node-tab tier-' + g.vip + '">'
        + tierLabel(g.vip) + '（' + (g.nodes.some(function (n) { return n.mainland; }) ? '内地' : '海外') + '）</span>'
        + '<span class="cnt">' + g.nodes.length + ' 个 · ' + (open ? '▲' : '▼') + '</span>';
      head.onclick = function () {
        nodeCollapsed[g.vip] = open;
        renderNodePicker();
      };
      list.appendChild(head);
      if (!open) { return; }

      g.nodes.forEach(function (node) {
        var id = String(node.id);
        var item = document.createElement('button');
        item.type = 'button';
        item.className = 'node-pick-item' + (id === selected ? ' sel' : '');
        var name = document.createElement('span');
        name.className = 'np-name';
        name.textContent = '#' + id + ' ' + node.name;
        var tags = document.createElement('span');
        if (node.public_game) {
          var t1 = document.createElement('span'); t1.className = 'node-tag'; t1.textContent = '公开游戏'; tags.appendChild(t1);
        }
        if (node.in_use) {
          var t2 = document.createElement('span'); t2.className = 'node-tag used'; t2.textContent = '使用中'; tags.appendChild(t2);
        }
        if (node.band) {
          var t3 = document.createElement('span'); t3.className = 'node-tag band'; t3.textContent = node.band + 'M'; tags.appendChild(t3);
        }
        var meta = document.createElement('span');
        meta.className = 'np-meta';
        meta.textContent = node.host || (node.description || (node.mainland ? '国内' : '海外'));
        item.appendChild(name);
        item.appendChild(tags);
        item.appendChild(meta);
        item.onclick = function () {
          $('tunnel-new-node').value = id;
          nodeTier = g.vip;
          nodeTierTab = id;
          var panel = $('tunnel-node-pick');
          if (panel) { panel.hidden = true; }
          renderNodePicker();
        };
        list.appendChild(item);
      });
    });
    updateNodeButton();
  }

  /** 域名模式按钮：禁用 / 自动 / 自定义。 */
  function bindDomainMode() {
    var wrap = $('tunnel-domain-mode');
    if (!wrap) { return; }
    wrap.onclick = function (event) {
      var target = event.target;
      var btn = target && target.closest ? target.closest('button[data-mode]') : null;
      if (!btn) { return; }
      tunnelDomainMode = btn.getAttribute('data-mode');
      var buttons = wrap.querySelectorAll('button[data-mode]');
      for (var i = 0; i < buttons.length; i++) {
        buttons[i].classList.toggle('on', buttons[i] === btn);
      }
      var auto = $('tunnel-new-remote');
      var custom = $('tunnel-custom-remote');
      if (auto) { auto.hidden = tunnelDomainMode !== 'auto'; }
      if (custom) { custom.hidden = tunnelDomainMode !== 'custom'; }
      if (tunnelDomainMode === 'auto') { fillTunnelDomain(false); }
    };
  }

  /** 把新建表单里当前选择的节点显示到按钮上。 */
  function initNewTunnelForm() {
    var nodeBtn = $('tunnel-node-btn');
    if (nodeBtn) {
      nodeBtn.onclick = function () {
        var panel = $('tunnel-node-pick');
        if (!panel) { return; }
        panel.hidden = !panel.hidden;
        if (!panel.hidden) { renderNodePicker(); }
      };
    }
    var done = $('tunnel-node-done');
    if (done) { done.onclick = function () { $('tunnel-node-pick').hidden = true; }; }
    var query = $('tunnel-node-query');
    if (query) { query.oninput = renderNodePicker; }
    var filters = $('tunnel-node-filters');
    if (filters) {
      filters.onclick = function (event) {
        var btn = event.target && event.target.closest ? event.target.closest('button[data-f]') : null;
        if (!btn) { return; }
        nodeFilterMode = btn.getAttribute('data-f');
        var buttons = filters.querySelectorAll('button[data-f]');
        for (var i = 0; i < buttons.length; i++) { buttons[i].classList.toggle('on', buttons[i] === btn); }
        renderNodePicker();
      };
    }
    var passGen = $('tunnel-pass-gen');
    if (passGen) {
      passGen.onclick = function () {
        var chars = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789';
        var text = '';
        for (var i = 0; i < 12; i++) { text += chars.charAt(Math.floor(Math.random() * chars.length)); }
        $('tunnel-new-password').value = text;
      };
    }
    bindDomainMode();
    updateNodeButton();
  }

  /** 自动读取账号可用域名并填入「访问域名」。 */
  async function fillTunnelDomain(manual) {
    var input = $('tunnel-new-remote');
    if (!input) {
      return;
    }
    try {
      var data = await api('GET', '/api/tunnel/domain');
      var value = (data && (data.suggested || data.domain)) || '';
      if (value) {
        input.value = value;
        $('tunnel-create-hint').textContent = '已填入域名 ' + value;
      } else if (manual) {
        toast('账号还没有可用域名，先去樱花后台申请子域', true);
      }
    } catch (error) {
      if (manual) {
        toast('域名读取失败：' + error.message, true);
      }
    }
  }

  // 0.9.3：隧道类型只有 TCP / UDP。
  function syncTunnelTypeFields() {
    var typeInput = $('tunnel-new-type');
    if (!typeInput) {
      return;
    }
    var ip = $('tunnel-new-ip');
    if (ip && !ip.value.trim()) {
      ip.value = '127.0.0.1';
    }
  }

  async function createTunnel() {
    var name = $('tunnel-new-name').value.trim();
    if (!name) {
      toast('先填隧道名称', true);
      $('tunnel-new-name').focus();
      return;
    }
    var node = $('tunnel-new-node').value;
    var port = Number($('tunnel-new-port').value) || 0;
    var kind = ($('tunnel-new-type') && $('tunnel-new-type').value) || 'tcp';
    var localIp = (($('tunnel-new-ip') && $('tunnel-new-ip').value) || '127.0.0.1').trim();
    var remote = '';
    if (tunnelDomainMode === 'custom') {
      remote = (($('tunnel-custom-remote') && $('tunnel-custom-remote').value) || '').trim();
    } else if (tunnelDomainMode === 'auto') {
      remote = (($('tunnel-new-remote') && $('tunnel-new-remote').value) || '').trim();
    }
    var note = (($('tunnel-new-note') && $('tunnel-new-note').value) || '').trim();
    var password = (($('tunnel-new-password') && $('tunnel-new-password').value) || '').trim();
    if (!node) {
      toast('先选一个节点', true);
      return;
    }
    if (!port) {
      toast('本地端口不能为空', true);
      return;
    }

    $('tunnel-create-hint').textContent = '创建中…';
    try {
      var data = await api('POST', '/api/tunnel/remote/create', {
        name: name,
        node: node,
        port: port,
        local_ip: localIp,
        type: kind,
        remote: remote,
        note: note,
        password: password
      });
      $('tunnel-create-hint').textContent = '已创建 #' + data.id;
      // 新隧道直接并入启用集合，并让 frpc 按新集合重起。
      var ids = (tunnelLast.ids || []).map(String);
      if (ids.indexOf(String(data.id)) < 0) {
        ids.push(String(data.id));
      }
      await api('POST', '/api/tunnel/config', { tunnel: ids.join(','), enabled: ids });
      await api('POST', '/api/tunnel/toggle', { id: String(data.id), on: true });
      toast('隧道 #' + data.id + ' 已创建并启用');
      await loadTunnel();
      loadRemote();
    } catch (error) {
      $('tunnel-create-hint').textContent = '';
      toast(error.message, true);
    }
  }

  async function startTunnel() {
    try {
      var data = await api('POST', '/api/tunnel/start', {});
      toast(data.note || 'frpc 已启动');
      loadTunnel();
    } catch (error) {
      toast(error.message, true);
    }
  }

  async function stopTunnel() {
    try {
      var data = await api('POST', '/api/tunnel/stop', {});
      toast(data.note || 'frpc 已停止');
      loadTunnel();
    } catch (error) {
      toast(error.message, true);
    }
  }

  function openMods(item) {
    modsState.id = item.id;
    modsState.name = item.name || item.id;
    $('mods-title').textContent = 'Mods · ' + modsState.name;
    $('mods-crumb').textContent = '加载中';
    show($('mods'));
    loadMods();
  }

  async function loadMods() {
    try {
      renderMods(await api('GET', modsRoot() + '/mods'));
    } catch (error) {
      toast('读取 Mod 列表失败：' + error.message, true);
    }
  }

  function renderMods(data) {
    data = data || {};
    var mods = data.mods || [];
    var dir = data.dir || 'horizon-mods';
    $('mods-crumb').textContent = mods.length + ' 个 · ' + dir + '/';
    fillNote($('mods-note'), '这里列出实例目录 ' + dir + '/ 下的所有文件。Horizon 只加载 wasm32 编译的 .hmod 组件；'
      + '.hmod 可在这里启停，其他文件仅供查看 / 删除。启用状态写在 '
      + (data.index || 'horizon-mods.txt') + ' 的 mod.<id>:true|false，改动需重启实例生效。');

    var box = $('mods-list');
    box.innerHTML = '';
    if (!mods.length) {
      var empty = document.createElement('div');
      empty.className = 'muted';
      empty.textContent = '还没有 mod。点右上角「上传Mods」把编好的服务端 mod 传进来。';
      box.appendChild(empty);
      return;
    }

    mods.forEach(function (entry) {
      var row = document.createElement('div');
      row.className = 'file-row';

      var icon = document.createElement('span');
      icon.className = 'file-icon';
      icon.textContent = entry.is_mod ? '🧩' : '📄';
      row.appendChild(icon);

      var name = document.createElement('span');
      name.className = 'file-name';
      name.textContent = entry.file;
      row.appendChild(name);

      var meta = document.createElement('span');
      meta.className = 'file-size';
      meta.textContent = formatSize(entry.size || 0);
      row.appendChild(meta);

      var badge = document.createElement('span');
      badge.className = 'mod-badge';
      badge.textContent = entry.is_mod ? (entry.enabled ? '已启用' : '已停用') : '普通文件';
      row.appendChild(badge);

      var actions = document.createElement('span');
      actions.className = 'file-actions';
      if (entry.is_mod) {
        actionButton(actions, entry.enabled ? '停用' : '启用', entry.enabled ? 'ghost' : 'primary', function () {
          toggleMod(entry);
        });
      }
      actionButton(actions, '删除', 'danger', function () {
        removeMod(entry);
      });
      row.appendChild(actions);

      box.appendChild(row);
    });
  }

  async function toggleMod(entry) {
    try {
      await api('PUT', modsRoot() + '/mods', { file: entry.file, enabled: !entry.enabled });
      toast((entry.enabled ? '已停用 ' : '已启用 ') + entry.file + '，重启实例后生效');
      await loadMods();
    } catch (error) {
      toast('切换失败：' + error.message, true);
    }
  }

  async function removeMod(entry) {
    var ok = await confirmBox('删除 mod', '删除 ' + entry.file + '？文件会从实例目录移除。', true);
    if (!ok) {
      return;
    }
    try {
      await api('DELETE', modsRoot() + '/mods', { file: entry.file });
      toast('已删除 ' + entry.file);
      await loadMods();
    } catch (error) {
      toast('删除失败：' + error.message, true);
    }
  }

  async function handleModUpload(event) {
    var files = event.target.files || [];
    if (!files.length) {
      return;
    }
    var done = 0;
    for (var index = 0; index < files.length; index += 1) {
      var file = files[index];
      try {
        var data = await readAsBase64(file);
        await api('POST', modsRoot() + '/mods', { name: file.name, data: data, enabled: true });
        done += 1;
      } catch (error) {
        toast('上传 ' + file.name + ' 失败：' + error.message, true);
      }
    }
    if (done) {
      toast('已上传 ' + done + ' 个 mod，重启实例后加载');
    }
    await loadMods();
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
    $('settings-crumb').textContent = '读取配置文件…';
    $('settings-sections').innerHTML = '';
    $('settings-port').innerHTML = '';
    show($('settings'));
    await Promise.all([loadConfig(), loadPort()]);
  }

  async function loadConfig() {
    try {
      var data = await api('GET', settingsBase() + '/config');
      settings.schema = data && data.schema ? data.schema : null;
      settings.configFile = (data && data.file) || 'server.properties';
      settings.synced = !!(data && data.synced);
      settings.values = {};
      settings.originals = {};
      settings.controls = {};
      renderSections();
      $('settings-crumb').textContent = settings.configFile
        + ' · 共 ' + ((settings.schema && settings.schema.total) || 0) + ' 项'
        + (settings.synced
          ? ' · 已与面板同步'
          : ' · 端口与磁盘配置不一致，保存设置后生效');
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
      head.appendChild(el('span', 'muted',
        (data.port_key || 'server-port') + ' · ' + (data.file || 'server.properties')));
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
        (data.synced
          ? '面板与配置文件已同步'
          : '注意：面板端口 ' + data.game_port + ' 与磁盘 ' + data.disk_port + ' 不一致，以磁盘配置为准')
        + ' · 关联端口 · query ' + (data.query_port || '-')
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

    $('console-close').onclick = closeConsole;
    $('top-copy').onclick = copyLan;
    setupGlobalSidebar();
    applyCustomTheme();
    setupMobileNav();
    bindAppSettings();
    bindDevicePage();
    bindQqBot();
    // 0.9.5：新建入口放到「服务器」页，首页只做简单概览。
    var serversNew = $('servers-new');
    if (serversNew) {
      serversNew.onclick = function () { openCreateModal(); };
    }
    var serversClose = $('servers-close');
    if (serversClose) {
      serversClose.onclick = function () { hide($('servers-page')); };
    }
    var topRefresh = $('top-refresh');
    if (topRefresh) {
      topRefresh.onclick = function () { loadStatus(); loadMetrics(); };
    }
    bindConsolePage();
    bindPullRefresh();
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

    $('create-close').onclick = closeCreateModal;
    $('cp-rc-start').onclick = function () { cpAct('start'); };
    $('cp-rc-stop').onclick = function () { cpAct('stop'); };
    $('cp-rc-restart').onclick = function () { cpAct('restart'); };
    $('cp-rc-log').onclick = function () {
      if (cpState.item) { showLogs(cpState.item); }
    };
    $('create').onclick = createInstance;
    // 0.2.8：切换引擎时重建版本下拉（Fabric 全量 / Rust 锁定 26.3）。
    $('new-engine').onchange = function () {
      refreshEngineUi().catch(function (error) {
        toast(error.message, true);
      });
    };
    $('new-game').onchange = rememberFabricPick;
    $('new-port-random').onclick = randomNewPort;
    // 0.5.3：存放路径选择。
    $('new-storage').onchange = refreshStorageHint;
    $('new-storage-custom').oninput = refreshStorageHint;
    $('new-port').oninput = function () {
      window.clearTimeout(checkNewPort.timer);
      checkNewPort.timer = window.setTimeout(checkNewPort, 350);
    };

    $('settings-close').onclick = function () {
      hide($('settings'));
    };
    $('launch-close').onclick = function () {
      hide($('launch'));
    };
    $('launch-save').onclick = saveLaunch;
    $('launch-reload').onclick = reloadLaunch;
    $('launch-main-detect').onclick = detectMainFromJar;
    // 0.5.0：在线搭建。
    $('setup-close').onclick = closeSetup;
    $('setup-start').onclick = submitSetup;
    $('setup-filter').oninput = function () {
      filterSetupVersions(this.value);
    };
    $('settings-save').onclick = saveSettings;
    $('settings-reset').onclick = resetSettings;
    $('settings-discard').onclick = function () {
      loadConfig().catch(function (error) {
        toast(error.message, true);
      });
    };

    $('white-close').onclick = function () {
      hide($('white'));
    };
    $('white-refresh').onclick = loadWhitelist;
    $('white-add').onclick = function () {
      addWhitelistPlayer();
    };
    $('mods-close').onclick = function () {
      hide($('mods'));
    };
    $('mods-refresh').onclick = loadMods;
    // 0.5.6：内网穿透
    $('tunnel-close').onclick = closeTunnel;
    $('tunnel-save').onclick = saveTunnel;
    $('tunnel-start').onclick = startTunnel;
    $('tunnel-stop').onclick = stopTunnel;
    $('tunnel-create').onclick = createTunnel;
    var autoDomain = $('tunnel-remote-auto');
    if (autoDomain) {
      autoDomain.onclick = function () { fillTunnelDomain(true); };
    }
    // 0.9.6：面板穿透改成按钮，名称、本机地址、8081 端口全部自动填好。
    var panelQuick = $('tunnel-panel-quick');
    if (panelQuick) {
      panelQuick.onclick = function () {
        $('tunnel-new-name').value = '面板穿透';
        $('tunnel-new-note').value = 'MC Node 面板专用';
        $('tunnel-new-ip').value = '127.0.0.1';
        $('tunnel-new-port').value = String(location.port || 8081);
        $('tunnel-new-type').value = 'tcp';
        syncTunnelTypeFields();
        fillTunnelDomain(false);
        toast('已填好面板穿透：本地 127.0.0.1:' + (location.port || 8081));
      };
    }
    initNewTunnelForm();
    bindTunnelTabs();
    bindTunnelSettings();
    // 0.5.4：备份与回档抽屉
    $('backups-close').onclick = closeBackups;
    // 0.6.6：玩家概览
    $('players-close').onclick = closePlayers;
    $('players-refresh').onclick = loadPlayers;
    $('backups-refresh').onclick = function () {
      loadBackups().catch(function (error) {
        toast(error.message, true);
      });
    };
    $('backups-create').onclick = createBackup;
    $('mods-upload').onclick = function () {
      var input = $('mods-input');
      input.value = '';
      input.click();
    };
    $('mods-input').onchange = handleModUpload;
    $('md-close').onclick = closeModDownload;
    $('md-search-btn').onclick = function () { searchMods(); };
    $('md-query').onkeydown = function (event) {
      if (event.key === 'Enter') { searchMods(); }
    };
    Array.prototype.forEach.call(document.querySelectorAll('.md-hot-btn'), function (button) {
      button.onclick = function () { searchMods(button.getAttribute('data-query')); };
    });
    $('dl-cancel').onclick = function () { hide($('dl-modal')); };
    $('dl-instance').onchange = syncDlPath;
    $('dl-path').oninput = updateDlPreview;
    $('dl-browse').onclick = function () { browseDlDir(); };
    $('dl-confirm').onclick = confirmDl;
    $('shortcuts-close').onclick = closeShortcuts;
    $('cmd-cancel').onclick = function () {
      hide($('cmd-modal'));
    };
    $('cmd-send').onclick = sendShortcutCommand;
    $('cmd-choice').onchange = updateCommandPreview;
    $('cmd-player').oninput = updateCommandPreview;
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
    $('files-dir-upload').onclick = uploadDirectory;
    $('files-dir-input').onchange = handleDirUpload;
    // 0.4.1：压缩 / 解压 / 上传压缩包 / 浏览器制作压缩包 / 多选
    $('files-compress').onclick = compressSelected;
    $('files-upload-zip').onclick = function () {
      var input = $('files-zip-input');
      input.value = '';
      input.click();
    };
    $('files-zip-input').onchange = handleZipUpload;
    $('files-make-zip').onclick = function () {
      var input = $('files-makezip-input');
      input.setAttribute('webkitdirectory', '');
      input.setAttribute('directory', '');
      input.value = '';
      input.click();
    };
    $('files-makezip-input').onchange = handleMakeZip;
    $('files-select-all').onchange = function () {
      var rows = document.querySelectorAll('#files-list .file-row[data-path]');
      var turnOn = this.checked;
      for (var i = 0; i < rows.length; i++) {
        var path = rows[i].getAttribute('data-path');
        var box = rows[i].querySelector('.file-check');
        if (turnOn) {
          state.selected[path] = true;
        } else {
          delete state.selected[path];
        }
        if (box) {
          box.checked = turnOn;
        }
      }
      updateSelectionBar();
    };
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
    // 0.2.8：初始化引擎/版本下拉（含 JRE 就绪状态提示）。
    loadEngines().catch(function (error) {
      toast('读取引擎清单失败：' + error.message, true);
    });
    // 0.5.3：资源实时监测与存放路径选项。
    loadStorageRoots().then(refreshStorageHint);
    loadMetrics().catch(function () {});
    refreshTunnelBrief();
    if (!metricsTimer) {
      metricsTimer = window.setInterval(function () {
        loadMetrics().catch(function () {});
        refreshTunnelBrief();
      }, 3000);
    }
  }

  /* ---------------- 0.8.4：下拉刷新 + 悬浮刷新键 ---------------- */

  var pullStart = null;
  var pulling = false;

  function refreshAll() {
    loadStatus();
    loadNet();
    loadMetrics().catch(function () {});
    refreshTunnelBrief();
    if (cpState.item && document.body.classList.contains('cp-open')) {
      cpPoll();
      cpMetrics();
      cpOnline();
    }
  }

  function setPullText(text) {
    var indicator = document.getElementById('pull-indicator');
    if (indicator) {
      indicator.textContent = text;
    }
  }

  function bindPullRefresh() {
    window.addEventListener('touchstart', function (event) {
      var target = event.target;
      if (window.scrollY > 0 || !target || target.closest) {
        if (target && target.closest && target.closest('.app-side, .cp-log, .inline-console, .drawer')) {
          return;
        }
      }
      if (window.scrollY > 0) {
        return;
      }
      pullStart = event.touches[0].clientY;
      pulling = false;
    }, { passive: true });
    window.addEventListener('touchmove', function (event) {
      if (pullStart === null) {
        return;
      }
      var delta = event.touches[0].clientY - pullStart;
      if (delta <= 0) {
        return;
      }
      pulling = true;
      var indicator = document.getElementById('pull-indicator');
      if (indicator) {
        indicator.style.transform = 'translate(-50%, ' + Math.min(delta * 0.5, 90) + 'px)';
        indicator.classList.add('show');
      }
      setPullText(delta > 70 ? '松开刷新' : '下拉刷新');
    }, { passive: true });
    window.addEventListener('touchend', function () {
      if (pullStart === null) {
        return;
      }
      var need = pulling;
      pullStart = null;
      pulling = false;
      var indicator = document.getElementById('pull-indicator');
      if (!indicator) {
        return;
      }
      if (need) {
        setPullText('刷新中…');
        refreshAll();
        window.setTimeout(function () {
          indicator.classList.remove('show');
          indicator.style.transform = 'translate(-50%, -60px)';
        }, 700);
      } else {
        indicator.classList.remove('show');
        indicator.style.transform = 'translate(-50%, -60px)';
      }
    }, { passive: true });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
  } else {
    start();
  }
})();
