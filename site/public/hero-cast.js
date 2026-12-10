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

    var doneRow = workbench.querySelector('[data-wb-done-row]');
    var doneBtn = workbench.querySelector('[data-wb-done-btn]');
    var doneLabel = workbench.querySelector('[data-wb-done-label]');
    var nowCount = workbench.querySelector('[data-wb-now-count]');
    if (doneRow && doneBtn) {
      var isDone = false;
      doneBtn.addEventListener('click', function () {
        isDone = !isDone;
        doneRow.classList.toggle('is-done', isDone);
        doneBtn.setAttribute('aria-pressed', isDone ? 'true' : 'false');
        if (doneLabel) doneLabel.textContent = isDone ? 'undo' : 'done';
        if (nowCount) nowCount.textContent = isDone ? '4' : '5';
        if (statusEl) {
          statusEl.textContent = isDone
            ? 'Marked Samir Patel done · press e or click Undo to restore'
            : 'Enter open · r reply · e done here · ? keys';
        }
      });
    }

    var copyRefBtn = workbench.querySelector('[data-wb-copy-ref]');
    var archiveView = workbench.querySelector('[data-wb-view="archive"]');
    if (copyRefBtn) {
      var copyTimer = null;
      function flashCopy(label, statusMsg, active) {
        if (copyTimer) clearTimeout(copyTimer);
        copyRefBtn.textContent = label;
        copyRefBtn.classList.toggle('is-active', !!active);
        if (statusEl && archiveView && !archiveView.hidden) {
          statusEl.textContent = statusMsg;
        }
        copyTimer = setTimeout(function () {
          copyRefBtn.textContent = 'Copy ref';
          copyRefBtn.classList.remove('is-active');
        }, 1800);
      }

      copyRefBtn.addEventListener('click', function () {
        var ref = copyRefBtn.dataset.wbCopyRef || 'K7QX2M';
        if (!navigator.clipboard || !navigator.clipboard.writeText) {
          flashCopy('Select ref', 'Clipboard unavailable · select ' + ref + ' manually', false);
          return;
        }
        navigator.clipboard
          .writeText(ref)
          .then(function () {
            flashCopy('Copied', 'Copied ' + ref + ' to clipboard', true);
          })
          .catch(function () {
            flashCopy('Copy failed', 'Copy failed · select ' + ref + ' manually', false);
          });
      });
    }

    var proofCard = workbench.querySelector('[data-wb-proof-card]');
    var applyBtn = null;
    var rejectBtn = null;
    var exactBtn = null;
    var resetBtn = null;
    if (proofCard) {
      var proofKicker = proofCard.querySelector('[data-wb-proof-kicker]');
      var proofSummary = proofCard.querySelector('[data-wb-proof-summary]');
      var proofList = proofCard.querySelector('[data-wb-proof-list]');
      var proofExact = proofCard.querySelector('[data-wb-proof-exact]');
      applyBtn = proofCard.querySelector('[data-wb-proof-action="apply"]');
      rejectBtn = proofCard.querySelector('[data-wb-proof-action="reject"]');
      exactBtn = proofCard.querySelector('[data-wb-proof-action="exact"]');
      resetBtn = proofCard.querySelector('[data-wb-proof-action="reset"]');

      function setProofState(state) {
        if (!proofKicker || !proofSummary) return;
        var activeEl = document.activeElement;
        if (state === 'apply') {
          var moveFocusToReset = activeEl === applyBtn || activeEl === rejectBtn || activeEl === exactBtn;
          proofKicker.textContent = 'Applied · 14 build notices archived';
          proofSummary.textContent = 'Submitted the frozen preview selection. Provider sync queued.';
          if (proofList) proofList.hidden = true;
          if (proofExact) proofExact.hidden = true;
          if (applyBtn) applyBtn.hidden = true;
          if (rejectBtn) rejectBtn.hidden = true;
          if (exactBtn) {
            exactBtn.hidden = true;
            exactBtn.setAttribute('aria-expanded', 'false');
          }
          if (resetBtn) {
            resetBtn.hidden = false;
            resetBtn.textContent = 'Reset preview';
            if (moveFocusToReset) resetBtn.focus();
          }
          if (statusEl) statusEl.textContent = 'Archived 14 build notices · click Reset preview to replay';
        } else if (state === 'reject') {
          var moveFocusOnReject = activeEl === applyBtn || activeEl === rejectBtn || activeEl === exactBtn;
          proofKicker.textContent = 'Sent back · 0 messages changed';
          proofSummary.textContent = 'Proof dismissed. All 14 CI notices stay untouched in your inbox.';
          if (proofList) proofList.hidden = true;
          if (proofExact) proofExact.hidden = true;
          if (applyBtn) applyBtn.hidden = true;
          if (rejectBtn) rejectBtn.hidden = true;
          if (exactBtn) {
            exactBtn.hidden = true;
            exactBtn.setAttribute('aria-expanded', 'false');
          }
          if (resetBtn) {
            resetBtn.hidden = false;
            resetBtn.textContent = 'Review proof again';
            if (moveFocusOnReject) resetBtn.focus();
          }
          if (statusEl) statusEl.textContent = 'Sent back · nothing changed';
        } else {
          var moveFocusToApply = activeEl === resetBtn;
          proofKicker.textContent = 'Proof · 14 matching build notices';
          proofSummary.textContent = 'All are CI notifications older than a day. No person is waiting on you.';
          if (proofList) proofList.hidden = false;
          if (proofExact) proofExact.hidden = true;
          if (applyBtn) applyBtn.hidden = false;
          if (rejectBtn) rejectBtn.hidden = false;
          if (exactBtn) {
            exactBtn.hidden = false;
            exactBtn.setAttribute('aria-expanded', 'false');
          }
          if (resetBtn) resetBtn.hidden = true;
          if (moveFocusToApply && applyBtn) applyBtn.focus();
          if (statusEl) statusEl.textContent = 'y apply proof · n send back · x exact call';
        }
      }

      if (applyBtn) applyBtn.addEventListener('click', function () { setProofState('apply'); });
      if (rejectBtn) rejectBtn.addEventListener('click', function () { setProofState('reject'); });
      if (resetBtn) resetBtn.addEventListener('click', function () { setProofState('idle'); });
      if (exactBtn && proofExact) {
        exactBtn.addEventListener('click', function () {
          var show = proofExact.hidden;
          proofExact.hidden = !show;
          exactBtn.setAttribute('aria-expanded', show ? 'true' : 'false');
          if (statusEl) {
            statusEl.textContent = show
              ? 'Showing exact CLI pipeline behind this proof'
              : 'y apply proof · n send back · x exact call';
          }
        });
      }
    }

    workbench.addEventListener('keydown', function (event) {
      if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      var tag = event.target && event.target.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
      var key = event.key.toLowerCase();
      var activeView = modeViews.find(function (view) { return !view.hidden; });
      if (!activeView) return;
      var mode = activeView.dataset.wbView;
      if (mode === 'now' && key === 'e' && doneBtn) {
        event.preventDefault();
        doneBtn.click();
      } else if (mode === 'archive' && key === 'y' && copyRefBtn) {
        event.preventDefault();
        copyRefBtn.click();
      } else if (mode === 'assistant') {
        if (key === 'y' && applyBtn && !applyBtn.hidden) {
          event.preventDefault();
          applyBtn.click();
        } else if (key === 'n' && rejectBtn && !rejectBtn.hidden) {
          event.preventDefault();
          rejectBtn.click();
        } else if (key === 'x' && exactBtn && !exactBtn.hidden) {
          event.preventDefault();
          exactBtn.click();
        }
      }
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
