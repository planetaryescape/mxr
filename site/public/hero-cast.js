(function () {
  var cast = document.querySelector('.hero-cast');
  if (cast) {
    var radios = Array.from(cast.querySelectorAll('.hero-cast-radio'));
    var panes = Array.from(cast.querySelectorAll('.hero-cast-pane'));
    var toggle = cast.querySelector('.hero-cast-motion');

    if (toggle && radios.length === panes.length) {
      var reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
      var paused = reducedMotion.matches;

      function selectedPane() {
        var index = radios.findIndex(function (radio) {
          return radio.checked;
        });
        return panes[index] || null;
      }

      function selectedVideo() {
        var pane = selectedPane();
        return pane ? pane.querySelector('.hero-cast-video') : null;
      }

      function allVideos() {
        return Array.from(cast.querySelectorAll('.hero-cast-video'));
      }

      function running(video) {
        return !!video && !video.paused && !video.ended && !video.error;
      }

      function label() {
        var video = selectedVideo();
        if (!video) {
          toggle.hidden = true;
          return;
        }
        toggle.hidden = false;
        var next = running(video) ? 'pause' : 'play';
        toggle.textContent = next;
        toggle.setAttribute('aria-label', next.charAt(0).toUpperCase() + next.slice(1) + ' demo');
      }

      var attempt = 0;

      function failed(video, token) {
        if (token !== attempt || video !== selectedVideo()) return;
        paused = true;
        label();
      }

      function play(video) {
        if (!video.getAttribute('src') && video.dataset.src) {
          video.src = video.dataset.src;
        }
        var token = ++attempt;
        try {
          var started = video.play();
          if (started) {
            started.catch(function () {
              failed(video, token);
            });
          }
        } catch (error) {
          failed(video, token);
        }
      }

      function reveal(video) {
        if (!video || !video.dataset.poster) return;
        video.poster = video.dataset.poster;
        delete video.dataset.poster;
        var fallback = video.querySelector('img[data-src]');
        if (fallback && fallback.dataset.src) fallback.src = fallback.dataset.src;
      }

      function sync() {
        var active = selectedVideo();
        reveal(active);
        allVideos().forEach(function (video) {
          if (video === active && !paused) play(video);
          else video.pause();
        });
        label();
      }

      function setPaused(next) {
        paused = next;
        sync();
      }

      radios.forEach(function (radio) {
        radio.addEventListener('change', sync);
      });

      function track(event) {
        var video = selectedVideo();
        if (event.target !== video) return;
        paused = !running(video);
        label();
      }

      allVideos().forEach(function (video) {
        ['play', 'pause', 'ended', 'error'].forEach(function (type) {
          video.addEventListener(type, track);
        });
      });

      toggle.addEventListener('click', function () {
        setPaused(!paused);
      });

      reducedMotion.addEventListener('change', function (event) {
        setPaused(event.matches);
      });

      setPaused(paused);
    }
  }

  var workbench = document.querySelector('[data-mxr-workbench]');
  if (workbench) {
    var modeButtons = Array.from(workbench.querySelectorAll('[data-wb-tab]'));
    var modeViews = Array.from(workbench.querySelectorAll('[data-wb-view]'));
    var statusEl = workbench.querySelector('[data-wb-status]');
    var searchEl = workbench.querySelector('[data-wb-search]');

    function selectMode(name, focusBtn) {
      modeButtons.forEach(function (btn) {
        var active = btn.dataset.wbTab === name;
        btn.classList.toggle('active', active);
        btn.setAttribute('aria-selected', active ? 'true' : 'false');
        btn.setAttribute('tabindex', active ? '0' : '-1');
        if (active && focusBtn) btn.focus();
      });
      modeViews.forEach(function (view) {
        var active = view.dataset.wbView === name;
        view.hidden = !active;
      });
      var activeBtn = modeButtons.find(function (btn) {
        return btn.dataset.wbTab === name;
      });
      if (statusEl && activeBtn && activeBtn.dataset.wbHint) {
        statusEl.textContent = activeBtn.dataset.wbHint;
      }
      if (searchEl && activeBtn && activeBtn.dataset.wbQuery) {
        searchEl.textContent = activeBtn.dataset.wbQuery;
      }
    }

    modeButtons.forEach(function (btn, idx) {
      btn.addEventListener('click', function () {
        selectMode(btn.dataset.wbTab, false);
      });
      btn.addEventListener('keydown', function (event) {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
          event.preventDefault();
          var next = modeButtons[(idx + 1) % modeButtons.length];
          selectMode(next.dataset.wbTab, true);
        } else if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
          event.preventDefault();
          var prev = modeButtons[(idx - 1 + modeButtons.length) % modeButtons.length];
          selectMode(prev.dataset.wbTab, true);
        } else if (event.key === 'Home') {
          event.preventDefault();
          selectMode(modeButtons[0].dataset.wbTab, true);
        } else if (event.key === 'End') {
          event.preventDefault();
          selectMode(modeButtons[modeButtons.length - 1].dataset.wbTab, true);
        }
      });
    });
  }

  var searchDemo = document.querySelector('[data-search-demo]');
  if (searchDemo) {
    var presetBtns = Array.from(searchDemo.querySelectorAll('[data-search-preset]'));
    var presetPanels = Array.from(searchDemo.querySelectorAll('[data-search-panel]'));
    var cmdEl = searchDemo.querySelector('[data-search-cmd-text]');

    presetBtns.forEach(function (btn) {
      btn.addEventListener('click', function () {
        var id = btn.dataset.searchPreset;
        presetBtns.forEach(function (b) {
          var active = b === btn;
          b.classList.toggle('active', active);
          b.setAttribute('aria-pressed', active ? 'true' : 'false');
        });
        presetPanels.forEach(function (panel) {
          panel.hidden = panel.dataset.searchPanel !== id;
        });
        if (cmdEl && btn.dataset.searchQuery) {
          cmdEl.textContent = btn.dataset.searchQuery;
        }
      });
    });
  }
})();
