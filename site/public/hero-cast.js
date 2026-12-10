(function () {
  var cast = document.querySelector('.hero-cast');
  if (!cast) return;

  var radios = Array.from(cast.querySelectorAll('.hero-cast-radio'));
  var panes = Array.from(cast.querySelectorAll('.hero-cast-pane'));
  var toggle = cast.querySelector('.hero-cast-motion');
  if (!toggle || radios.length !== panes.length) return;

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
      if (started) started.catch(function () { failed(video, token); });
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
})();
