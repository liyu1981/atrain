/* atrain static site — theme, navigation, search, TOC, code copy. */
(function () {
  "use strict";

  var root = document.documentElement;
  var body = document.body;
  var isDocs = body.classList.contains("page-docs");

  /* ----------------------------------------------------------------------
     Theme
     ---------------------------------------------------------------------- */

  var themeToggle = document.querySelector(".theme-toggle");
  var themeMeta = document.querySelector('meta[name="theme-color"]');
  var mqDark = window.matchMedia("(prefers-color-scheme: dark)");
  var MODE_ORDER = ["light", "dark", "system"];

  function savedMode() {
    var v = null;
    try {
      v = localStorage.getItem("atrain-theme");
    } catch (e) {}
    return v === "light" || v === "dark" ? v : "system";
  }

  function resolveMode(mode) {
    return mode === "system" ? (mqDark.matches ? "dark" : "light") : mode;
  }

  function paint(mode) {
    var theme = resolveMode(mode);
    root.dataset.theme = theme;
    root.dataset.mode = mode;
    if (themeMeta) {
      themeMeta.setAttribute("content", theme === "light" ? "#f8fafc" : "#080c14");
    }
  }

  function label(mode) {
    if (!themeToggle) return;
    var next = MODE_ORDER[(MODE_ORDER.indexOf(mode) + 1) % MODE_ORDER.length];
    var text =
      "Theme: " + mode + (mode === "system" ? " (following OS)" : "") + " — click for " + next;
    themeToggle.setAttribute("title", text);
    themeToggle.setAttribute("aria-label", text);
  }

  function setMode(mode, persist) {
    paint(mode);
    label(mode);
    if (persist) {
      try {
        localStorage.setItem("atrain-theme", mode);
      } catch (e) {}
    }
  }

  if (themeToggle) {
    // Inject the "auto" icon shown while following the system preference.
    var auto = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    auto.setAttribute("class", "icon-auto");
    auto.setAttribute("viewBox", "0 0 24 24");
    auto.setAttribute("width", "18");
    auto.setAttribute("height", "18");
    auto.setAttribute("fill", "none");
    auto.setAttribute("stroke", "currentColor");
    auto.setAttribute("stroke-width", "1.8");
    auto.setAttribute("aria-hidden", "true");
    var circle = document.createElementNS("http://www.w3.org/2000/svg", "circle");
    circle.setAttribute("cx", "12");
    circle.setAttribute("cy", "12");
    circle.setAttribute("r", "9");
    var half = document.createElementNS("http://www.w3.org/2000/svg", "path");
    half.setAttribute("d", "M12 3a9 9 0 0 1 0 18Z");
    half.setAttribute("fill", "currentColor");
    half.setAttribute("stroke", "none");
    auto.appendChild(circle);
    auto.appendChild(half);
    themeToggle.insertBefore(auto, themeToggle.firstChild);

    themeToggle.addEventListener("click", function () {
      var next = MODE_ORDER[(MODE_ORDER.indexOf(savedMode()) + 1) % MODE_ORDER.length];
      setMode(next, true);
    });
    // Keep following the OS while in system mode.
    mqDark.addEventListener("change", function () {
      if (savedMode() === "system") setMode("system", false);
    });
    setMode(savedMode(), false);
  }

  /* ----------------------------------------------------------------------
     Mobile sidebar
     ---------------------------------------------------------------------- */

  var menuToggle = document.querySelector(".menu-toggle");
  var overlay = document.getElementById("sidebar-overlay");
  var sidebar = document.getElementById("docs-sidebar");

  function setSidebar(open) {
    if (!sidebar) return;
    body.classList.toggle("sidebar-open", open);
    if (overlay) overlay.hidden = !open;
    if (menuToggle) menuToggle.setAttribute("aria-expanded", String(open));
  }

  if (menuToggle && sidebar) {
    menuToggle.addEventListener("click", function () {
      setSidebar(!body.classList.contains("sidebar-open"));
    });
  }

  if (overlay) {
    overlay.addEventListener("click", function () {
      setSidebar(false);
    });
  }

  if (sidebar) {
    sidebar.addEventListener("click", function (event) {
      if (event.target.closest("a")) setSidebar(false);
    });
  }

  /* ----------------------------------------------------------------------
     Helpers
     ---------------------------------------------------------------------- */

  function escapeHtml(value) {
    return String(value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function escapeRegExp(value) {
    return String(value).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function highlight(value, query) {
    var escaped = escapeHtml(value);
    if (!query) return escaped;
    try {
      var re = new RegExp("(" + escapeRegExp(query) + ")", "ig");
      return escaped.replace(re, "<mark>$1</mark>");
    } catch (e) {
      return escaped;
    }
  }

  function collapse(value) {
    return String(value).replace(/\s+/g, " ").trim();
  }

  function makeSnippet(text, query) {
    var lower = text.toLowerCase();
    var q = query.toLowerCase();
    var index = lower.indexOf(q);
    if (index === -1) {
      var head = text.slice(0, 170);
      return escapeHtml(head) + (text.length > head.length ? "…" : "");
    }
    var start = Math.max(0, index - 70);
    var end = Math.min(text.length, index + query.length + 110);
    return (
      (start > 0 ? "…" : "") +
      highlight(text.slice(start, end), query) +
      (end < text.length ? "…" : "")
    );
  }

  /* ----------------------------------------------------------------------
     Search
     ---------------------------------------------------------------------- */

  var dialog = document.getElementById("search-dialog");
  var input = document.getElementById("search-input");
  var resultsEl = document.getElementById("search-results");
  var searchTrigger = document.querySelector("[data-search-open]");
  var searchClose = document.querySelector("[data-search-close]");
  var activeIndex = -1;
  var searchArticles = [];
  var searchBase = body.getAttribute("data-search-base") || "";

  // Localized search messages live on the dialog (Base.astro); English here is
  // only a fallback so the dialog still works if the attributes are missing.
  function searchMsg(name, fallback) {
    if (dialog) {
      var value = dialog.getAttribute("data-" + name);
      if (value) return value;
    }
    return fallback;
  }

  var fallbackIndex = [
    { id: "installation", title: "Installation", section: "Getting started", desc: "Build atrain from source, install the binary, and verify the toolchain." },
    { id: "quick-start", title: "Quick start", section: "Getting started", desc: "Create a scratch archive, stage demo sessions, seal, and browse from the CLI." },
    { id: "core-concepts", title: "Core concepts", section: "Getting started", desc: "Canonical records, staging, shards, catalogs, query projection, and single-writer sync." },
    { id: "atrain-spec", title: "Atrain Spec", section: "Getting started", desc: "Normative spec for the atrain archive format: manifest fields, canonical records, shard integrity, catalogs, media packs, and links." },
    { id: "scanning-real-sessions", title: "Scanning real sessions", section: "CLI", desc: "Configure sources, scan incrementally, redact secrets, and save sessions." },
    { id: "browsing-and-filtering", title: "Browsing and filtering", section: "CLI", desc: "List sessions with SQL filters, sort, paginate, and inspect archive statistics." },
    { id: "searching", title: "Searching", section: "CLI", desc: "Full-text search with FTS5, filters, snippets, and pagination." },
    { id: "inspecting-a-session", title: "Inspecting a session", section: "CLI", desc: "Render session timelines as text, JSON, or canonical JSONL." },
    { id: "tags-notes-and-diffs", title: "Tags, notes, and diffs", section: "CLI", desc: "Annotate sessions without rewriting shards, and compare two sessions structurally." },
    { id: "exporting", title: "Exporting", section: "CLI", desc: "Export sessions as Markdown, JSON, or canonical JSONL." },
    { id: "git-automation", title: "Git automation", section: "CLI", desc: "Save, sync, preflight checks, hooks, cron, and Git LFS." },
    { id: "configuration", title: "Configuration", section: "CLI", desc: "Every section of atrain.toml, from archive layout to sources and privacy." },
    { id: "terminal-ui", title: "Terminal UI", section: "TUI", desc: "Browse sessions, search, scan, seal, save, and run maintenance from the TUI." },
    { id: "web-viewer", title: "Web Viewer", section: "Web Viewer", desc: "Open public GitHub archives in the browser, explore views, search, and use the offline cache." },
    { id: "cli-reference", title: "CLI reference", section: "Reference", desc: "Every command and flag, with defaults and usage." },
    { id: "json-output-and-exit-codes", title: "JSON output and exit codes", section: "Reference", desc: "The stable JSON envelope, stdout/stderr contract, and exit codes." },
    { id: "privacy-and-redaction", title: "Privacy and redaction", section: "Reference", desc: "What is redacted, what is never read, and what the archive does not protect." },
    { id: "recovery-and-troubleshooting", title: "Recovery and troubleshooting", section: "Reference", desc: "Diagnose local state, query database, shard, and Git/LFS problems." },
    { id: "development", title: "Development", section: "Project", desc: "Build, test, lint, preview the site, and contribute." },
    { id: "faq", title: "FAQ", section: "Project", desc: "Common questions about sources, storage, privacy, Git, and archive size." }
  ];

  function collectSearchArticles() {
    searchArticles = Array.prototype.map.call(
      document.querySelectorAll(".doc-article"),
      function (article) {
        var header = article.querySelector(".page-header h1");
        var eyebrow = article.querySelector(".eyebrow");
        var headings = Array.prototype.map.call(
          article.querySelectorAll("h2[id], h3[id]"),
          function (heading) {
            return { id: heading.id, text: collapse(heading.textContent) };
          }
        );
        var clone = article.cloneNode(true);
        Array.prototype.forEach.call(clone.querySelectorAll(".code-copy"), function (button) {
          button.remove();
        });
        return {
          id: article.id,
          title: header ? collapse(header.textContent) : article.id,
          section: eyebrow ? collapse(eyebrow.textContent) : "Docs",
          text: collapse(clone.textContent),
          headings: headings
        };
      }
    );
  }

  function renderEmpty(message) {
    activeIndex = -1;
    resultsEl.innerHTML = '<div class="search-empty">' + escapeHtml(message) + "</div>";
  }

  function renderResults(results, query) {
    activeIndex = results.length ? 0 : -1;
    if (!results.length) {
      renderEmpty(
        searchMsg(
          "no-matches",
          'No matches for “__QUERY__”. Try a broader term.'
        ).replace("__QUERY__", () => query)
      );
      return;
    }

    resultsEl.innerHTML = results
      .map(function (result, index) {
        return (
          '<a class="search-result' +
          (index === activeIndex ? " active" : "") +
          '" href="' +
          result.href +
          '" role="option" data-index="' +
          index +
          '">' +
          '<div class="search-result-meta">' +
          escapeHtml(result.meta) +
          "</div>" +
          '<div class="search-result-title">' +
          highlight(result.title, query) +
          "</div>" +
          '<div class="search-result-snippet">' +
          result.snippet +
          "</div>" +
          "</a>"
        );
      })
      .join("");
  }

  function updateActiveResult() {
    var nodes = resultsEl.querySelectorAll(".search-result");
    Array.prototype.forEach.call(nodes, function (node, index) {
      node.classList.toggle("active", index === activeIndex);
    });
    var active = nodes[activeIndex];
    if (active && active.scrollIntoView) {
      active.scrollIntoView({ block: "nearest" });
    }
  }

  function pageHref(page, anchor) {
    return searchBase + page + ".html" + (anchor ? "#" + anchor : "");
  }

  function runSearch() {
    var query = input.value.trim();
    if (!query) {
      renderEmpty(
        searchMsg(
          "empty-query",
          "Type to search the docs, or jump to a section from the sidebar."
        )
      );
      return;
    }

    var q = query.toLowerCase();
    var results = [];

    if (window.ATRAIN_SEARCH_INDEX && window.ATRAIN_SEARCH_INDEX.length) {
      window.ATRAIN_SEARCH_INDEX.forEach(function (article) {
        var titleMatch = article.title.toLowerCase().indexOf(q) !== -1;
        var sectionMatch = article.section.toLowerCase().indexOf(q) !== -1;
        var descMatch = (article.desc || "").toLowerCase().indexOf(q) !== -1;
        var textIndex = article.text.toLowerCase().indexOf(q);
        var heading = article.headings.filter(function (item) {
          return item.text.toLowerCase().indexOf(q) !== -1;
        })[0];

        if (!titleMatch && !sectionMatch && !descMatch && textIndex === -1 && !heading) return;

        var score =
          (titleMatch ? 100 : 0) +
          (heading ? 30 : 0) +
          (sectionMatch ? 20 : 0) +
          (descMatch ? 15 : 0) +
          (textIndex !== -1 ? 10 : 0);

        results.push({
          href: pageHref(article.page, heading ? heading.id : null),
          meta: heading ? article.section + " · " + article.title : article.section,
          title: heading ? heading.text : article.title,
          snippet: makeSnippet(article.text, query),
          score: score
        });
      });
    } else if (searchArticles.length) {
      var currentPage = window.location.pathname.split("/").pop() || "";
      searchArticles.forEach(function (article) {
        var titleMatch = article.title.toLowerCase().indexOf(q) !== -1;
        var sectionMatch = article.section.toLowerCase().indexOf(q) !== -1;
        var textIndex = article.text.toLowerCase().indexOf(q);
        var heading = article.headings.filter(function (item) {
          return item.text.toLowerCase().indexOf(q) !== -1;
        })[0];

        if (!titleMatch && !sectionMatch && textIndex === -1 && !heading) return;

        var score =
          (titleMatch ? 100 : 0) +
          (heading ? 30 : 0) +
          (sectionMatch ? 20 : 0) +
          (textIndex !== -1 ? 10 : 0);

        results.push({
          href: currentPage + "#" + (heading ? heading.id : article.id),
          meta: heading ? article.section + " · " + article.title : article.section,
          title: heading ? heading.text : article.title,
          snippet: makeSnippet(article.text, query),
          score: score
        });
      });
    } else {
      fallbackIndex.forEach(function (item) {
        var haystack = (item.title + " " + item.section + " " + item.desc).toLowerCase();
        if (haystack.indexOf(q) === -1) return;
        results.push({
          href: "docs/" + item.id + ".html",
          meta: item.section,
          title: item.title,
          snippet: highlight(item.desc, query),
          score:
            (item.title.toLowerCase().indexOf(q) !== -1 ? 100 : 0) +
            (item.section.toLowerCase().indexOf(q) !== -1 ? 20 : 0) +
            10
        });
      });
    }

    results.sort(function (a, b) {
      return b.score - a.score || a.title.localeCompare(b.title);
    });

    renderResults(results.slice(0, 12), query);
  }

  function openSearch() {
    if (!dialog || !input) return;
    if (isDocs) collectSearchArticles();
    input.value = "";
    renderEmpty(
      isDocs
        ? searchMsg(
            "empty-docs",
            "Type to search every guide, reference page, and command."
          )
        : searchMsg(
            "empty-home",
            "Type to search the documentation, or open the docs to search full text."
          )
    );
    if (!dialog.open) dialog.showModal();
    body.classList.add("search-open");
    window.setTimeout(function () {
      input.focus();
      input.select();
    }, 10);
  }

  function closeSearch() {
    if (dialog && dialog.open) dialog.close();
    body.classList.remove("search-open");
  }

  if (searchTrigger) {
    searchTrigger.addEventListener("click", openSearch);
  }

  if (searchClose) {
    searchClose.addEventListener("click", closeSearch);
  }

  if (dialog) {
    dialog.addEventListener("close", function () {
      body.classList.remove("search-open");
    });

    dialog.addEventListener("click", function (event) {
      if (event.target === dialog) closeSearch();
    });
  }

  if (input) {
    input.addEventListener("input", runSearch);

    input.addEventListener("keydown", function (event) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        var count = resultsEl.querySelectorAll(".search-result").length;
        if (!count) return;
        activeIndex = (activeIndex + 1) % count;
        updateActiveResult();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        var total = resultsEl.querySelectorAll(".search-result").length;
        if (!total) return;
        activeIndex = (activeIndex - 1 + total) % total;
        updateActiveResult();
      } else if (event.key === "Enter") {
        var active = resultsEl.querySelector(".search-result.active");
        if (active) {
          event.preventDefault();
          var href = active.getAttribute("href");
          closeSearch();
          if (href.charAt(0) === "#") window.location.hash = href;
          else window.location.href = href;
        }
      }
    });
  }

  if (resultsEl) {
    resultsEl.addEventListener("click", function (event) {
      if (event.target.closest(".search-result")) closeSearch();
    });
  }

  document.addEventListener("keydown", function (event) {
    var target = event.target;
    var typing =
      target &&
      (target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.isContentEditable);

    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (dialog && dialog.open) closeSearch();
      else openSearch();
      return;
    }

    if (event.key === "/" && !typing && !(dialog && dialog.open)) {
      event.preventDefault();
      openSearch();
    }

    if (event.key === "Escape" && body.classList.contains("sidebar-open")) {
      setSidebar(false);
    }
  });

  /* ----------------------------------------------------------------------
     Docs: sidebar active state, dynamic TOC, scroll spy
     ---------------------------------------------------------------------- */

  var toc = document.querySelector(".docs-toc");
  var tocList = toc ? toc.querySelector(".toc-list") : null;
  var sidebarLinks = Array.prototype.slice.call(
    document.querySelectorAll(".docs-sidebar a")
  );
  var articles = Array.prototype.slice.call(document.querySelectorAll(".doc-article"));
  var currentArticle = null;
  var scrollTicking = false;

  function buildToc(article) {
    if (!toc || !tocList) return;
    var headings = Array.prototype.slice.call(
      article.querySelectorAll("h2[id], h3[id]")
    );
    if (!headings.length) {
      toc.classList.add("is-empty");
      tocList.innerHTML = "";
      return;
    }
    toc.classList.remove("is-empty");
    // Build a hierarchy (h2 -> h3) so the table of contents shows levels.
    var root = { level: 1, children: [] };
    var stack = [root];
    headings.forEach(function (heading) {
      var level = heading.tagName === "H2" ? 2 : 3;
      while (stack.length > 1 && stack[stack.length - 1].level >= level) stack.pop();
      var node = {
        level: level,
        id: heading.id,
        text: escapeHtml(collapse(heading.textContent)),
        children: []
      };
      stack[stack.length - 1].children.push(node);
      stack.push(node);
    });
    var renderToc = function (node) {
      var items = node.children
        .map(function (child) {
          return (
            '<li class="toc-level-' +
            child.level +
            '"><a href="#' +
            child.id +
            '">' +
            child.text +
            "</a>" +
            (child.children.length ? renderToc(child) : "") +
            "</li>"
          );
        })
        .join("");
      return "<ul>" + items + "</ul>";
    };
    tocList.innerHTML = renderToc(root);
  }

  function setActiveArticle(article) {
    if (article === currentArticle) return;
    currentArticle = article;

    sidebarLinks.forEach(function (link) {
      var href = link.getAttribute("href") || "";
      link.classList.toggle("active", href.split("/").pop() === article.id + ".html");
    });

    buildToc(article);
    updateActiveHeading();
  }

  function updateActiveHeading() {
    if (!toc) return;
    var links = Array.prototype.slice.call(toc.querySelectorAll("a"));
    var active = null;
    var threshold = 132;

    links.forEach(function (link) {
      var id = link.getAttribute("href").slice(1);
      var heading = document.getElementById(id);
      if (!heading) return;
      if (heading.getBoundingClientRect().top <= threshold) active = link;
    });

    links.forEach(function (link) {
      link.classList.toggle("active", link === active);
    });
  }

  function onScroll() {
    if (scrollTicking) return;
    scrollTicking = true;
    window.requestAnimationFrame(function () {
      if (articles.length) {
        var active = articles[0];
        var threshold = 140;
        articles.forEach(function (article) {
          if (article.getBoundingClientRect().top <= threshold) active = article;
        });
        setActiveArticle(active);
        updateActiveHeading();
      }
      scrollTicking = false;
    });
  }

  if (articles.length) {
    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", onScroll, { passive: true });
    window.addEventListener("hashchange", function () {
      window.setTimeout(onScroll, 50);
    });
    onScroll();
  }

  /* ----------------------------------------------------------------------
     Code blocks: copy button
     ---------------------------------------------------------------------- */

  function fallbackCopy(text) {
    var area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try {
      document.execCommand("copy");
    } catch (e) {}
    document.body.removeChild(area);
  }

  function copyText(text, done) {
    var finish = function () {
      done();
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(finish, function () {
        fallbackCopy(text);
        finish();
      });
    } else {
      fallbackCopy(text);
      finish();
    }
  }

  function flashCopied(button) {
    if (!button.hasAttribute("data-copy-label")) {
      button.setAttribute("data-copy-label", button.textContent);
    }
    var label = button.getAttribute("data-copy-label");
    button.textContent = "Copied";
    button.classList.add("is-copied");
    window.clearTimeout(button._copyTimer);
    button._copyTimer = window.setTimeout(function () {
      button.textContent = label;
      button.classList.remove("is-copied");
    }, 1400);
  }

  Array.prototype.forEach.call(document.querySelectorAll("[data-copy]"), function (button) {
    button.addEventListener("click", function () {
      copyText(button.getAttribute("data-copy") || "", function () {
        flashCopied(button);
      });
    });
  });

  Array.prototype.forEach.call(document.querySelectorAll(".prose .highlight"), function (block) {
    var button = document.createElement("button");
    button.type = "button";
    button.className = "code-copy";
    button.textContent = "Copy";
    button.setAttribute("aria-label", "Copy code");

    button.addEventListener("click", function () {
      var code = block.querySelector("code");
      var text = code ? code.innerText : block.innerText;
      copyText(text, function () {
        flashCopied(button);
      });
    });

    block.appendChild(button);
  });

  /* ----------------------------------------------------------------------
     Quick start: installation tabs
     ---------------------------------------------------------------------- */

  Array.prototype.forEach.call(document.querySelectorAll("[data-install-card]"), function (card) {
    var tabs = Array.prototype.slice.call(card.querySelectorAll('[role="tab"]'));
    var panels = Array.prototype.slice.call(card.querySelectorAll('[role="tabpanel"]'));
    if (!tabs.length) return;

    function selectTab(tab, moveFocus) {
      tabs.forEach(function (item) {
        var selected = item === tab;
        item.setAttribute("aria-selected", String(selected));
        item.tabIndex = selected ? 0 : -1;
      });
      var panelId = tab.getAttribute("aria-controls");
      panels.forEach(function (panel) {
        panel.hidden = panel.id !== panelId;
      });
      if (moveFocus) tab.focus();
    }

    tabs.forEach(function (tab, index) {
      tab.addEventListener("click", function () {
        selectTab(tab, false);
      });
      tab.addEventListener("keydown", function (event) {
        var next = null;
        if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
        else if (event.key === "ArrowLeft") next = (index - 1 + tabs.length) % tabs.length;
        else if (event.key === "Home") next = 0;
        else if (event.key === "End") next = tabs.length - 1;
        else return;
        event.preventDefault();
        selectTab(tabs[next], true);
      });
    });

    var initial = tabs.filter(function (tab) {
      return tab.getAttribute("aria-selected") === "true";
    })[0];
    selectTab(initial || tabs[0], false);
  });

  /* ----------------------------------------------------------------------
     Demos: screenshot carousels with lightbox
     ---------------------------------------------------------------------- */

  var lightboxState = null; // { root, onKey }

  function closeLightbox() {
    if (!lightboxState) return;
    document.removeEventListener("keydown", lightboxState.onKey);
    lightboxState.root.parentNode.removeChild(lightboxState.root);
    document.body.classList.remove("lightbox-open");
    lightboxState = null;
  }

  function openLightbox(api, index) {
    closeLightbox();

    var root = document.createElement("div");
    root.className = "lightbox";
    root.setAttribute("role", "dialog");
    root.setAttribute("aria-modal", "true");
    root.setAttribute("aria-label", "Screenshot viewer");

    var backdrop = document.createElement("div");
    backdrop.className = "lightbox-backdrop";

    var frame = document.createElement("figure");
    frame.className = "lightbox-frame";
    var img = document.createElement("img");
    var caption = document.createElement("figcaption");
    frame.appendChild(img);
    frame.appendChild(caption);

    function makeButton(className, label, svg) {
      var button = document.createElement("button");
      button.type = "button";
      button.className = "lightbox-btn " + className;
      button.setAttribute("aria-label", label);
      button.innerHTML = svg;
      root.appendChild(button);
      return button;
    }

    var closeBtn = makeButton("lightbox-close", "Close screenshot viewer", '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 6 6 18M6 6l12 12"/></svg>');
    var prevBtn = makeButton("lightbox-prev", "Previous screenshot", '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m15 18-6-6 6-6"/></svg>');
    var nextBtn = makeButton("lightbox-next", "Next screenshot", '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 18 6-6-6-6"/></svg>');

    root.appendChild(backdrop);
    root.appendChild(frame);
    document.body.appendChild(root);
    document.body.classList.add("lightbox-open");

    function render(i) {
      api.go(i); // keep the carousel behind in sync
      var slide = api.slides[i];
      var image = slide.querySelector("img");
      img.src = image.getAttribute("src");
      img.alt = image.getAttribute("alt") || "";
      var cap = slide.querySelector("figcaption");
      if (cap && cap.textContent) {
        caption.textContent = cap.textContent;
        caption.hidden = false;
      } else {
        caption.hidden = true;
      }
    }

    function step(delta) {
      render((api.index() + delta + api.slides.length) % api.slides.length);
    }

    function onKey(event) {
      if (event.key === "Escape") closeLightbox();
      else if (event.key === "ArrowLeft") step(-1);
      else if (event.key === "ArrowRight") step(1);
    }

    closeBtn.addEventListener("click", closeLightbox);
    backdrop.addEventListener("click", closeLightbox);
    prevBtn.addEventListener("click", function () {
      step(-1);
    });
    nextBtn.addEventListener("click", function () {
      step(1);
    });
    document.addEventListener("keydown", onKey);

    render(index);
    closeBtn.focus();
    lightboxState = { root: root, onKey: onKey };
  }

  Array.prototype.forEach.call(document.querySelectorAll("[data-carousel]"), function (carousel) {
    var track = carousel.querySelector(".carousel-track");
    var dotsWrap = carousel.querySelector(".carousel-dots");
    var prevButton = carousel.querySelector("[data-carousel-prev]");
    var nextButton = carousel.querySelector("[data-carousel-next]");
    var slides = Array.prototype.slice.call(carousel.querySelectorAll(".carousel-slide"));
    if (!track || !dotsWrap || slides.length < 2) return;

    var index = 0;
    var dots = slides.map(function (slide, i) {
      var dot = document.createElement("button");
      dot.type = "button";
      dot.className = "carousel-dot";
      dot.setAttribute("aria-label", "Show screenshot " + (i + 1) + " of " + slides.length);
      dot.addEventListener("click", function () {
        go(i);
      });
      dotsWrap.appendChild(dot);
      return dot;
    });

    function go(next) {
      index = (next + slides.length) % slides.length;
      track.style.transform = "translateX(-" + index * 100 + "%)";
      dots.forEach(function (dot, i) {
        dot.classList.toggle("is-active", i === index);
        dot.setAttribute("aria-current", i === index ? "true" : "false");
      });
      slides.forEach(function (slide, i) {
        if (i === index) slide.removeAttribute("aria-hidden");
        else slide.setAttribute("aria-hidden", "true");
      });
    }

    if (prevButton) {
      prevButton.addEventListener("click", function () {
        go(index - 1);
      });
    }
    if (nextButton) {
      nextButton.addEventListener("click", function () {
        go(index + 1);
      });
    }

    slides.forEach(function (slide, i) {
      slide.addEventListener("click", function () {
        openLightbox(
          {
            go: go,
            index: function () {
              return index;
            },
            slides: slides
          },
          i
        );
      });
    });

    go(0);
  });

  /* ----------------------------------------------------------------------
     External links in prose
     ---------------------------------------------------------------------- */

  Array.prototype.forEach.call(
    document.querySelectorAll(".prose a[href^='http']"),
    function (link) {
      link.target = "_blank";
      link.rel = "noopener";
    }
  );

  /* ----------------------------------------------------------------------
     Platform-aware search shortcut label
     ---------------------------------------------------------------------- */

  if (!/Mac|iPhone|iPad|iPod/.test(navigator.platform)) {
    Array.prototype.forEach.call(document.querySelectorAll(".search-kbd"), function (el) {
      el.textContent = "Ctrl K";
    });
  }
})();
