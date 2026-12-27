(function (config) {
  "use strict";
  var root = document.documentElement;
  var pending = new Map();
  var nextRequest = 1;
  var banner = null;

  var waiting = [];
  var sending = false;

  function sendNext() {
    sending = waiting.length > 0;
    if (!sending) return;
    location.href = config.base + "?" + waiting.shift();
    setTimeout(sendNext, 50);
  }

  function send(command, params) {
    var query = new URLSearchParams(params || {});
    query.set("desktop", command);
    query.set("token", config.token);
    waiting.push(query.toString());
    if (!sending) sendNext();
  }

  function request(command, params) {
    return new Promise(function (resolve) {
      var id = String(nextRequest++);
      pending.set(id, resolve);
      send(command, Object.assign({ request: id }, params));
    });
  }

  if (config.platform === "macos") root.setAttribute("data-desktop", "macos");

  var INTERACTIVE = [
    "a",
    "button",
    "input",
    "select",
    "textarea",
    "label",
    "summary",
    "iframe",
    "[contenteditable]:not([contenteditable='false'])",
    "[tabindex]:not([tabindex='-1'])",
    "[role='button']",
    "[role='link']",
    "[role='menuitem']",
    "[role='option']",
    "[role='tab']",
    "[data-desktop-drag='false']",
  ].join(",");

  function titleBarHeight() {
    var value = parseFloat(getComputedStyle(root).getPropertyValue("--desktop-titlebar-h"));
    return Number.isFinite(value) ? value : 48;
  }

  function onTitleBar(event) {
    return (
      event.button === 0 &&
      root.hasAttribute("data-desktop") &&
      event.clientY < titleBarHeight() &&
      event.target instanceof Element &&
      !event.target.closest(INTERACTIVE)
    );
  }

  window.addEventListener(
    "mousedown",
    function (event) {
      if (!onTitleBar(event)) return;
      event.preventDefault();
      if (event.detail === 1) send("drag");
    },
    true,
  );
  window.addEventListener(
    "dblclick",
    function (event) {
      if (onTitleBar(event)) send("title-bar-double-click");
    },
    true,
  );

  function boxesTouch(a, b) {
    var gap = 8;
    return (
      a.left < b.right + gap &&
      a.right > b.left - gap &&
      a.top < b.bottom + gap &&
      a.bottom > b.top - gap
    );
  }

  function visibleBoxes(selector) {
    return Array.from(document.querySelectorAll(selector))
      .map(function (element) {
        return element.getBoundingClientRect();
      })
      .filter(function (box) {
        return box.width > 0 && box.height > 0;
      });
  }

  function placeBanner() {
    if (!banner) return;
    var size = { width: banner.offsetWidth, height: banner.offsetHeight };
    var main = document.getElementById("main");
    var area = main
      ? main.getBoundingClientRect()
      : { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    var taken = visibleBoxes(
      "[data-sonner-toast],[data-testid='promise-offer'],[role='dialog'],[role='alertdialog']",
    );
    var left = area.left + 16;
    var home = area.bottom - size.height - 16;
    var tops = [home]
      .concat(
        taken.map(function (box) {
          return box.top - size.height - 16;
        }),
      )
      .filter(function (top) {
        return top >= area.top;
      })
      .concat([area.top + 16, 6]);
    var free = tops.find(function (top) {
      var box = { left: left, right: left + size.width, top: top, bottom: top + size.height };
      return !taken.some(function (other) {
        return boxesTouch(box, other);
      });
    });
    banner.style.left = left + "px";
    banner.style.top = (free === undefined ? 6 : free) + "px";
  }

  function closeBanner(tell) {
    if (!banner) return;
    clearInterval(banner.follow);
    clearTimeout(banner.timer);
    banner.remove();
    banner = null;
    if (tell) send("banner-closed");
  }

  function bannerButton(label, primary, onClick) {
    var button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.style.cssText =
      "flex:none;font:inherit;padding:4px 10px;border-radius:4px;cursor:pointer;white-space:nowrap;" +
      (primary
        ? "font-weight:600;border:0;background:var(--primary,#5cd5fc);color:var(--primary-foreground,#001a22);"
        : "border:0;background:transparent;color:var(--muted-foreground,#a6b2bf);");
    button.addEventListener("click", onClick);
    return button;
  }

  function showBanner(detail) {
    closeBanner(false);
    banner = document.createElement("div");
    banner.id = "mxr-desktop-update-bar";
    banner.setAttribute("role", "status");
    banner.style.cssText =
      "position:fixed;z-index:2147483647;display:flex;align-items:center;gap:8px;box-sizing:border-box;" +
      "max-width:min(480px,calc(100vw - 112px));padding:8px 8px 8px 14px;border-radius:6px;" +
      "background:var(--popover,#1f2933);color:var(--popover-foreground,#e3e9f0);" +
      "border:1px solid var(--border-strong,#434f5b);box-shadow:0 8px 24px rgb(0 0 0 / 0.2);" +
      "font-family:inherit;font-size:13px;line-height:1.4;pointer-events:auto;";
    var text = document.createElement("span");
    text.textContent = detail.message;
    text.style.cssText = "flex:1 1 auto;min-width:0;";
    banner.appendChild(text);
    if (detail.action) {
      banner.appendChild(
        bannerButton(detail.action.label, true, function () {
          send("banner-action");
        }),
      );
    }
    banner.appendChild(
      bannerButton(detail.close, false, function () {
        closeBanner(true);
      }),
    );
    document.body.appendChild(banner);
    placeBanner();
    banner.follow = setInterval(placeBanner, 200);
    if (detail.closesAfterMs) {
      banner.timer = setTimeout(function () {
        closeBanner(true);
      }, detail.closesAfterMs);
    }
  }

  function setFullScreen(on) {
    if (on) root.setAttribute("data-desktop-fullscreen", "true");
    else root.removeAttribute("data-desktop-fullscreen");
  }

  function fitWindowButtons(scale) {
    root.style.setProperty("--desktop-titlebar-h", 48 / scale + "px");
    root.style.setProperty("--desktop-buttons-w", 88 / scale + "px");
  }

  window.addEventListener(config.token, function (event) {
    event.stopImmediatePropagation();
    var detail = event.detail;
    if (detail.type === "banner") showBanner(detail);
    else if (detail.type === "full-screen") setFullScreen(detail.on);
    else if (detail.type === "zoom") fitWindowButtons(detail.scale);
    else if (detail.type === "no-overlay") root.removeAttribute("data-desktop");
    else if (detail.type === "reply" && pending.has(detail.request)) {
      pending.get(detail.request)(detail.result);
      pending.delete(detail.request);
    }
  });

  Object.defineProperty(window, "mxrDesktop", {
    value: Object.freeze({
      platform: config.platform,
      version: config.version,
      reportsDownloads: true,
      getShortcut: function () {
        return request("get-shortcut");
      },
      setShortcut: function (keys) {
        return request("set-shortcut", keys == null ? {} : { keys: String(keys) });
      },
      refreshBadge: function () {
        send("refresh-badge");
      },
      startMxr: function () {
        return request("start-mxr");
      },
    }),
  });
})
