/* Strangecoin landing page — progressive enhancement only (ADR-0036 Amendment D).
   No analytics, no cookies, no third-party scripts. The page is fully readable
   with JavaScript disabled. */

(function () {
  "use strict";

  var root = document.documentElement;

  function applyTheme(theme) {
    if (theme === "dark" || theme === "light") {
      root.dataset.theme = theme;
    }
  }

  function initTheme() {
    var stored = null;
    try {
      stored = window.localStorage.getItem("strangecoin-theme");
    } catch (error) {
      stored = null;
    }
    if (stored === "dark" || stored === "light") {
      applyTheme(stored);
      return;
    }
    if (window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches) {
      applyTheme("dark");
    }
  }

  function initThemeToggle() {
    var button = document.getElementById("theme-toggle");
    if (!button) {
      return;
    }
    button.addEventListener("click", function () {
      var next = root.dataset.theme === "dark" ? "light" : "dark";
      applyTheme(next);
      try {
        window.localStorage.setItem("strangecoin-theme", next);
      } catch (error) {
        /* Storage can be unavailable in private mode; theme still applies. */
      }
    });
  }

  function initCopyButtons() {
    var buttons = document.querySelectorAll("[data-copy-target]");
    buttons.forEach(function (button) {
      button.addEventListener("click", function () {
        var targetId = button.getAttribute("data-copy-target");
        var target = targetId ? document.getElementById(targetId) : null;
        if (!target) {
          return;
        }
        var text = target.textContent || "";
        var original = button.textContent;
        function done() {
          button.textContent = "Copied";
          window.setTimeout(function () {
            button.textContent = original;
          }, 1600);
        }
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(text).then(done, function () {
            fallbackCopy(text, done);
          });
        } else {
          fallbackCopy(text, done);
        }
      });
    });
  }

  function fallbackCopy(text, done) {
    var area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try {
      if (document.execCommand("copy")) {
        done();
      }
    } catch (error) {
      /* Clipboard is a convenience; ignore unavailable APIs. */
    }
    document.body.removeChild(area);
  }

  function formatCount(value) {
    if (typeof value !== "number" || !isFinite(value) || value < 0) {
      return "";
    }
    return value.toLocaleString("en-US");
  }

  function initStarCount() {
    var counters = document.querySelectorAll("[data-star-count]");
    var note = document.querySelector("[data-star-note]");
    if (!counters.length || typeof fetch !== "function") {
      return;
    }
    fetch("https://api.github.com/repos/Reider85/strangecoin", {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then(function (response) {
        if (!response.ok) {
          throw new Error("GitHub API returned " + response.status);
        }
        return response.json();
      })
      .then(function (data) {
        var stars = formatCount(data.stargazers_count);
        if (!stars) {
          return;
        }
        counters.forEach(function (counter) {
          counter.textContent = stars + (data.stargazers_count === 1 ? " star" : " stars");
          counter.hidden = false;
        });
        if (note) {
          var forks = formatCount(data.forks_count);
          note.textContent =
            stars + (data.stargazers_count === 1 ? " star" : " stars") +
            (forks ? " · " + forks + (data.forks_count === 1 ? " fork" : " forks") : "") +
            " on GitHub right now.";
        }
      })
      .catch(function () {
        if (note) {
          note.textContent = "Star count unavailable offline — the GitHub button still works.";
        }
      });
  }

  function initReducedMotion() {
    if (!window.matchMedia || !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      return;
    }
    document.querySelectorAll("video[autoplay]").forEach(function (video) {
      video.removeAttribute("autoplay");
      video.pause();
    });
  }

  initTheme();
  initThemeToggle();
  initCopyButtons();
  initStarCount();
  initReducedMotion();
})();
