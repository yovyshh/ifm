(() => {
  const hasGsap = typeof window.gsap !== "undefined";
  const reducedMotion = typeof window.matchMedia === "function"
    ? window.matchMedia("(prefers-reduced-motion: reduce)")
    : { matches: false };
  let uiMotionEnabled = true;
  function motionOk() {
    return hasGsap && uiMotionEnabled && !reducedMotion.matches;
  }

  function applyUiPreferences() {
    let theme = "dark";
    let accent = "lime";
    try {
      theme = localStorage.getItem("ifm.theme") || "dark";
      accent = localStorage.getItem("ifm.accent") || "lime";
      const storedMotion = localStorage.getItem("ifm.motion");
      uiMotionEnabled = storedMotion === null ? true : storedMotion !== "false";
    } catch (_) {
      // Ignore storage access restrictions.
    }
    if (!["dark", "light"].includes(theme)) theme = "dark";
    if (!["lime", "cyan", "amber", "mono"].includes(accent)) accent = "lime";
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.accent = accent;
    const themeSel = $("set-theme-mode");
    if (themeSel) themeSel.value = theme;
    const accentSel = $("set-accent-mode");
    if (accentSel) accentSel.value = accent;
    const motionChk = $("chk-ui-motion");
    if (motionChk) motionChk.checked = uiMotionEnabled;
  }

  const invoke = (cmd, args = {}) => {
    if (window.__TAURI__ && window.__TAURI__.core) {
      return window.__TAURI__.core.invoke(cmd, args);
    }
    return Promise.reject(new Error("Tauri runtime unavailable"));
  };

  const state = {
    invOffset: 0,
    invLimit: 50,
    invTotal: 0,
    currentPlan: null,
    recoveryActive: false,
    organizer: {
      busy: false,
      phase: "idle",
      plan: null,
      result: null,
      hasConfig: false,
      overviewData: null,
      baselineTxIds: new Set(),
      txId: null,
      progressTimer: 0,
      progressInFlight: false,
      movingRows: [],
      pollError: null,
    },
  };

  const $ = (id) => document.getElementById(id);

  function clearInlineMotion(el) {
    if (!el) return;
    if (hasGsap) {
      gsap.set(el, { clearProps: "opacity,visibility,transform,clipPath" });
    } else {
      el.style.removeProperty("opacity");
      el.style.removeProperty("visibility");
      el.style.removeProperty("transform");
      el.style.removeProperty("clipPath");
    }
  }

  function enhanceAsciiArt() {
    const pre = $("ascii-art");
    if (!pre) return;
    const raw = pre.textContent;
    const inkWeight = (ch) => {
      if (ch === "█" || ch === "#" || ch === "@") return 3;
      if ("╔╗╚╝═║+*".includes(ch)) return 2;
      if (":-=|/\\[]<>".includes(ch)) return 1;
      return 0;
    };
    const frag = document.createDocumentFragment();
    for (const ch of raw) {
      if (ch === "\n" || ch === "\r") {
        frag.appendChild(document.createTextNode(ch));
      } else if (ch === " ") {
        const sp = document.createElement("span");
        sp.className = "ascii-space";
        sp.textContent = "\u00A0";
        frag.appendChild(sp);
      } else {
        const span = document.createElement("span");
        span.className = `ascii-glyph ascii-ink-${inkWeight(ch)}`;
        span.textContent = ch;
        frag.appendChild(span);
      }
    }
    pre.textContent = "";
    pre.appendChild(frag);
  }

  function animateAsciiArt() {
    if (!motionOk()) return;
    const pre = $("ascii-art");
    if (!pre) return;
    const glyphs = Array.from(pre.querySelectorAll(".ascii-glyph"));
    if (glyphs.length === 0) return;
    gsap.killTweensOf(glyphs);
    const accent = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#c8f56a";
    const tl = gsap.timeline({
      onInterrupt: () => gsap.set(glyphs, { autoAlpha: 1, clearProps: "opacity,visibility,color" }),
    });
    tl.fromTo(
      glyphs,
      { autoAlpha: 0.2, color: accent },
      {
        autoAlpha: 1,
        duration: 0.36,
        ease: "steps(3)",
        stagger: { each: 0.009, from: "start" },
        clearProps: "color,opacity,visibility",
      },
    );
  }

  let asciiLoopTimer = 0;
  function startAsciiLoop() {
    if (asciiLoopTimer) clearInterval(asciiLoopTimer);
    asciiLoopTimer = setInterval(() => {
      if (!document.hidden && motionOk()) {
        animateAsciiArt();
      }
    }, 20000);
  }

  function positionNavIndicator(animate) {
    const list = document.querySelector(".nav-list");
    const indicator = $("nav-indicator");
    if (!list || !indicator) return;
    const active = list.querySelector(".nav-btn.active");
    if (!active) return;
    list.classList.add("has-indicator");
    const x = active.offsetLeft;
    const width = active.offsetWidth;
    if (hasGsap) {
      if (animate && motionOk()) {
        gsap.to(indicator, {
          x,
          width,
          duration: 0.24,
          ease: "power3.out",
          overwrite: "auto",
        });
      } else {
        gsap.killTweensOf(indicator);
        gsap.set(indicator, { x, width, overwrite: "auto" });
      }
    } else {
      indicator.style.left = `${x}px`;
      indicator.style.width = `${width}px`;
    }
  }

  function animatePanelIn(panel) {
    if (!panel) return;
    if (!motionOk()) {
      if (hasGsap) {
        gsap.killTweensOf(panel);
        clearInlineMotion(panel);
      } else {
        panel.style.removeProperty("opacity");
        panel.style.removeProperty("visibility");
        panel.style.removeProperty("transform");
        panel.style.removeProperty("clipPath");
      }
      return;
    }
    gsap.killTweensOf(panel);
    gsap.fromTo(panel, { autoAlpha: 0, y: 8, clipPath: "inset(0 0 100% 0)" }, {
      autoAlpha: 1,
      y: 0,
      clipPath: "inset(0 0 0% 0)",
      duration: 0.28,
      ease: "power2.out",
      overwrite: "auto",
      clearProps: "opacity,visibility,transform,clipPath",
      onInterrupt: () => {
        gsap.set(panel, { autoAlpha: 1, y: 0, clearProps: "opacity,visibility,transform,clipPath" });
      },
    });
  }

  function animateRows(tbody) {
    if (!motionOk() || !tbody) return;
    const rows = Array.from(tbody.querySelectorAll("tr:not(.empty-row)")).slice(0, 24);
    if (rows.length === 0) return;
    gsap.fromTo(rows, { autoAlpha: 0, y: 6 }, {
      autoAlpha: 1,
      y: 0,
      duration: 0.2,
      ease: "power2.out",
      stagger: 0.012,
      overwrite: "auto",
      clearProps: "opacity,visibility,transform",
    });
  }

  const pixelStages = new Map();
  const pixelLabels = {
    scan: {
      idle: "Scanner idle",
      active: "Scanning files...",
      complete: "Scan complete",
      error: "Scan failed",
    },
    exec: {
      idle: "Execution idle",
      active: "Executing journaled moves...",
      complete: "Execution verified",
      error: "Execution failed",
    },
  };

  function buildPixelGrid(grid, cols, rows) {
    const frag = document.createDocumentFragment();
    const total = Math.max(0, cols * rows);
    for (let i = 0; i < total; i++) {
      const cell = document.createElement("span");
      cell.className = "pixel-cell";
      frag.appendChild(cell);
    }
    grid.textContent = "";
    grid.appendChild(frag);
    return Array.from(grid.children);
  }

  function buildPixelTicks(bar, count) {
    const frag = document.createDocumentFragment();
    const total = Math.max(0, count);
    for (let i = 0; i < total; i++) {
      const tick = document.createElement("span");
      tick.className = "pixel-tick";
      frag.appendChild(tick);
    }
    bar.textContent = "";
    bar.appendChild(frag);
    return Array.from(bar.children);
  }

  function initPixelStages() {
    for (const kind of ["scan", "exec"]) {
      const stage = $(`${kind}-stage`);
      if (!stage) continue;
      const grid = $(`${kind}-grid`);
      const bar = $(`${kind}-progress`);
      const label = $(`${kind}-stage-label`);
      const viewport = stage.querySelector(".pixel-viewport");
      const beam = stage.querySelector(".pixel-beam");
      const cols = Number(grid && grid.dataset.cols) || 24;
      const rows = Number(grid && grid.dataset.rows) || 6;
      const cells = grid ? buildPixelGrid(grid, cols, rows) : [];
      const ticks = bar ? buildPixelTicks(bar, cols * 2) : [];
      pixelStages.set(kind, {
        stage,
        viewport,
        beam,
        label,
        cols,
        rows,
        cells,
        ticks,
        timeline: null,
        labels: pixelLabels[kind] || pixelLabels.scan,
      });
    }
  }

  function pixelStageElements(ctrl) {
    return [...ctrl.cells, ...ctrl.ticks, ctrl.beam].filter(Boolean);
  }

  function clearPixelInline(elements) {
    if (!elements.length) return;
    if (hasGsap) {
      gsap.set(elements, { clearProps: "opacity,visibility,transform" });
    } else {
      for (const el of elements) {
        el.style.removeProperty("opacity");
        el.style.removeProperty("visibility");
        el.style.removeProperty("transform");
      }
    }
  }

  function killPixelStageMotion(ctrl) {
    if (hasGsap) {
      if (ctrl.timeline) {
        ctrl.timeline.kill();
        ctrl.timeline = null;
      }
      gsap.killTweensOf(pixelStageElements(ctrl));
    }
  }

  function startPixelStage(kind) {
    const ctrl = pixelStages.get(kind);
    if (!ctrl) return;
    killPixelStageMotion(ctrl);
    clearPixelInline(pixelStageElements(ctrl));
    ctrl.stage.classList.remove("is-complete", "is-error");
    ctrl.stage.classList.add("is-active");
    ctrl.stage.dataset.pixelState = "active";
    if (ctrl.label) ctrl.label.textContent = ctrl.labels.active;
    if (!motionOk()) return;
    const tl = gsap.timeline({ repeat: -1 });
    tl.fromTo(ctrl.cells, { opacity: 0.08 }, {
      opacity: 0.6,
      duration: 0.4,
      ease: "steps(4)",
      stagger: {
        each: 0.01,
        grid: [ctrl.rows, ctrl.cols],
        from: kind === "exec" ? "center" : "start",
      },
      yoyo: true,
      repeat: 1,
    }, 0);
    tl.fromTo(ctrl.beam, { x: 0 }, {
      x: () => (ctrl.viewport ? ctrl.viewport.clientWidth : 0),
      duration: 1.4,
      ease: "steps(12)",
    }, 0);
    tl.fromTo(ctrl.ticks, { opacity: 0.12 }, {
      opacity: 0.8,
      duration: 0.16,
      ease: "steps(1)",
      stagger: 0.018,
      yoyo: true,
      repeat: 1,
    }, 0);
    ctrl.timeline = tl;
  }

  function stopPixelStage(kind, outcome) {
    const ctrl = pixelStages.get(kind);
    if (!ctrl) return;
    killPixelStageMotion(ctrl);
    clearPixelInline(pixelStageElements(ctrl));
    const isError = outcome === "error";
    ctrl.stage.classList.remove("is-active");
    ctrl.stage.classList.toggle("is-complete", !isError);
    ctrl.stage.classList.toggle("is-error", isError);
    ctrl.stage.dataset.pixelState = isError ? "error" : "complete";
    if (ctrl.label) {
      ctrl.label.textContent = isError ? ctrl.labels.error : ctrl.labels.complete;
    }
    if (!motionOk()) return;
    gsap.fromTo(ctrl.cells, { opacity: 0.16 }, {
      opacity: 0.55,
      duration: 0.3,
      ease: "steps(3)",
      stagger: { each: 0.004, grid: [ctrl.rows, ctrl.cols] },
      clearProps: "opacity",
    });
    gsap.fromTo(ctrl.ticks, { opacity: 0.14 }, {
      opacity: 0.55,
      duration: 0.2,
      ease: "steps(2)",
      stagger: 0.004,
      clearProps: "opacity",
    });
  }

  function setStatNumber(el, value) {
    if (!el) return;
    const target = Number(value) || 0;
    const prevRaw = el.dataset.value;
    const prev = prevRaw === undefined ? 0 : Number(prevRaw) || 0;
    el.dataset.value = String(target);
    if (el._statTween) {
      el._statTween.kill();
      el._statTween = null;
    }
    if (!motionOk() || prev === target) {
      el.textContent = String(target);
      return;
    }
    const proxy = { v: prev };
    el.textContent = String(prev);
    el._statTween = gsap.to(proxy, {
      v: target,
      duration: 0.5,
      ease: "power2.out",
      onUpdate: () => {
        el.textContent = String(Math.round(proxy.v));
      },
      onComplete: () => {
        el.textContent = String(target);
        el._statTween = null;
      },
    });
  }

  function appendEmptyRow(tbody, colspan, message) {
    const tr = document.createElement("tr");
    tr.className = "empty-row";
    const td = document.createElement("td");
    td.className = "empty-cell";
    td.colSpan = colspan;
    td.textContent = message;
    tr.appendChild(td);
    tbody.appendChild(tr);
  }

  function showToast(msg, isError = false) {
    const el = $("toast");
    el.textContent = msg;
    el.style.borderColor = isError ? "var(--danger)" : "var(--accent)";
    el.classList.remove("hidden");
    clearTimeout(showToast._t);
    if (hasGsap) {
      if (showToast._in) showToast._in.kill();
      if (showToast._out) showToast._out.kill();
      showToast._in = null;
      showToast._out = null;
    }
    if (motionOk()) {
      showToast._in = gsap.fromTo(el, { autoAlpha: 0, y: 12 }, {
        autoAlpha: 1,
        y: 0,
        duration: 0.24,
        ease: "power2.out",
        overwrite: "auto",
      });
    } else if (hasGsap) {
      gsap.set(el, { clearProps: "opacity,visibility,transform" });
    } else {
      el.style.removeProperty("opacity");
      el.style.removeProperty("visibility");
      el.style.removeProperty("transform");
    }
    showToast._t = setTimeout(() => {
      if (motionOk()) {
        showToast._out = gsap.to(el, {
          autoAlpha: 0,
          y: 8,
          duration: 0.2,
          ease: "power1.in",
          overwrite: "auto",
          onComplete: () => {
            el.classList.add("hidden");
            gsap.set(el, { clearProps: "opacity,visibility,transform" });
            showToast._out = null;
          },
        });
      } else {
        if (hasGsap) {
          gsap.set(el, { clearProps: "opacity,visibility,transform" });
        } else {
          el.style.removeProperty("opacity");
          el.style.removeProperty("visibility");
          el.style.removeProperty("transform");
        }
        el.classList.add("hidden");
      }
    }, 4500);
  }

  function setBusy(text) {
    const label = $("sidebar-status");
    if (label) label.textContent = text;
    const dot = $("status-dot");
    const trimmed = String(text || "").trim();
    const busy = trimmed !== "" && trimmed !== "Ready" && trimmed !== "Error";
    if (dot) {
      dot.classList.toggle("busy", busy);
      dot.classList.toggle("error", trimmed === "Error");
    }
    document.body.classList.toggle("is-busy", busy);
  }

  function organizerBusyLabel() {
    const org = state.organizer;
    if (!org || !org.busy) return "";
    if (org.phase === "preparing") return "Scanning files...";
    if (org.phase === "awaiting-confirm") return "Review and confirm...";
    if (org.phase === "approving") return "Approving plan...";
    if (org.phase === "moving") return "Moving files...";
    return "Organizing files...";
  }

  function setIdleBusy() {
    if (organizerBusyLabel()) {
      setBusy(organizerBusyLabel());
      return;
    }
    setBusy("Ready");
  }

  const pendingLoads = new Set();
  let loadFailed = false;

  async function runLoader(label, work) {
    const token = { label };
    pendingLoads.add(token);
    if (pendingLoads.size === 1) loadFailed = false;
    setBusy(organizerBusyLabel() || label);
    try {
      await work();
    } catch (e) {
      loadFailed = true;
      showToast(String(e), true);
    } finally {
      pendingLoads.delete(token);
      if (loadFailed) {
        setBusy("Error");
      } else if (pendingLoads.size === 0) {
        setIdleBusy();
      } else {
        setBusy(organizerBusyLabel() || Array.from(pendingLoads).pop().label);
      }
      if (pendingLoads.size === 0) loadFailed = false;
    }
  }

  function fmtBytes(n) {
    if (!n || n <= 0) return "0 B";
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let i = 0;
    let v = n;
    while (v >= 1024 && i < units.length - 1) {
      v /= 1024;
      i++;
    }
    return `${v.toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
  }

  function badge(text, kind = "info") {
    const span = document.createElement("span");
    span.className = `badge badge-${kind}`;
    span.textContent = text;
    return span;
  }

  function statusKind(s) {
    if (["PROTECTED", "PROJECT_MEMBER", "DEPENDENCY_TARGET", "LOCKED", "BLOCKED", "ROLLBACK_REQUIRED", "PARTIAL_ROLLBACK", "FAILED", "AMBIGUOUS"].includes(s)) return "danger";
    if (["REVIEW", "MEDIUM", "HIGH", "DUPLICATE"].includes(s)) return "warn";
    if (["INDEPENDENT", "LOW", "COMMITTED", "VERIFIED", "APPROVED", "COMPLETED", "MOVE"].includes(s)) return "safe";
    return "info";
  }

  function outcomeForItem(item) {
    const action = item && item.action;
    const src = (item && item.src_path) || "";
    const dst = (item && item.dst_path) || "";
    const reasons = (item && item.risk_reasons) || [];
    const reasonText = Array.isArray(reasons) ? reasons.join(" ") : String(reasons);
    const hasReason = (name) => reasonText.includes(name);
    if (action === "MOVE") {
      return {
        marker: "[MOVE]",
        text: dst ? `Will move to ${dst}` : "Will move",
        kind: "move",
        src,
        dst,
      };
    }
    if (action === "REVIEW") {
      return { marker: "[REVIEW]", text: "Needs your review — not moved", kind: "review", src, dst };
    }
    if (action === "DUPLICATE") {
      return { marker: "[DUP]", text: "Duplicate — report only, not moved", kind: "duplicate", src, dst };
    }
    if (action === "PROTECT") {
      if (hasReason("project_member")) {
        return { marker: "[KEPT]", text: "Part of a project — left untouched", kind: "keep", src, dst };
      }
      if (hasReason("dependency_target")) {
        return { marker: "[KEPT]", text: "Needed by a project — left untouched", kind: "keep", src, dst };
      }
      if (hasReason("reparse_point")) {
        return { marker: "[KEPT]", text: "Link or junction — left untouched", kind: "keep", src, dst };
      }
      if (hasReason("cloud_or_offline")) {
        return { marker: "[KEPT]", text: "Cloud-only or offline — left untouched", kind: "keep", src, dst };
      }
      if (hasReason("locked")) {
        return { marker: "[KEPT]", text: "Locked — left untouched", kind: "keep", src, dst };
      }
      return { marker: "[KEPT]", text: "Protected file — left untouched", kind: "keep", src, dst };
    }
    return { marker: "[KEPT]", text: "Kept for safety — not moved", kind: "keep", src, dst };
  }

  function humanStatus(status) {
    const s = String(status || "");
    if (s === "INDEPENDENT") return "[MOVE] Ready";
    if (s === "PROJECT_MEMBER") return "[KEPT] Project file";
    if (s === "DEPENDENCY_TARGET") return "[KEPT] Dependency";
    if (s === "PROTECTED") return "[KEPT] Protected";
    if (s === "LOCKED") return "[KEPT] Locked";
    if (s === "REVIEW" || s === "NEEDS_REVIEW") return "[REVIEW] Needs review";
    if (s === "DUPLICATE") return "[DUP] Duplicate";
    return s || "[KEPT]";
  }

  function humanTxState(state) {
    const labels = {
      COMMITTED: "Moved",
      COMPLETED: "Completed",
      OPEN: "Open",
      EXECUTING: "Moving",
      VERIFIED: "Verified",
      ROLLBACK_REQUIRED: "Needs recovery",
      ROLLING_BACK: "Rolling back",
      ROLLED_BACK: "Restored",
      PARTIAL_ROLLBACK: "Partial recovery",
      ABORTED: "Aborted",
    };
    return labels[state] || String(state || "");
  }

  function operationLabel(state, _opType) {
    const s = String(state || "");
    if (s === "PENDING" || s === "INTENT_RECORDED") return { text: "Waiting", cls: "is-waiting" };
    if (s === "IN_PROGRESS") return { text: "Moving…", cls: "is-active" };
    if (s === "APPLIED") return { text: "Checking…", cls: "is-active" };
    if (s === "VERIFIED") return { text: "Moved", cls: "is-done" };
    if (s === "FAILED") return { text: "Failed", cls: "is-error" };
    if (s === "ROLLED_BACK") return { text: "Restored", cls: "is-waiting" };
    if (s === "SKIPPED") return { text: "Skipped", cls: "is-waiting" };
    if (s === "AMBIGUOUS") return { text: "Needs check", cls: "is-error" };
    return { text: s || "Waiting", cls: "is-waiting" };
  }

  function fetchPlanDetail(planId) {
    return invoke("cmd_load_plan", { planId });
  }

  function normalizeRootList(rawLines) {
    const seen = new Set();
    const out = [];
    for (const raw of rawLines || []) {
      let s = String(raw || "").trim();
      if (!s) continue;
      if (s.length > 3) s = s.replace(/[\\/]+$/, "");
      const key = s.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(s);
    }
    return out;
  }

  function renderRouterChips() {
    const container = $("router-folder-chips");
    const rootsInput = $("router-roots");
    if (!container || !rootsInput) return;
    const roots = normalizeRootList((rootsInput.value || "").split(/\r?\n/));
    container.textContent = "";
    if (roots.length === 0) {
      const hint = document.createElement("span");
      hint.className = "muted-small";
      hint.textContent = "No folders selected yet — click + add folder.";
      container.appendChild(hint);
      return;
    }
    for (const root of roots) {
      const chip = document.createElement("span");
      chip.className = "folder-chip";
      const label = document.createElement("span");
      label.className = "folder-chip-path";
      label.textContent = root;
      label.title = root;
      const rm = document.createElement("button");
      rm.type = "button";
      rm.className = "folder-chip-remove";
      rm.setAttribute("aria-label", `Remove ${root}`);
      rm.textContent = "[x]";
      rm.addEventListener("click", () => {
        const next = roots.filter((r) => r.toLowerCase() !== root.toLowerCase());
        rootsInput.value = next.join("\n");
        renderRouterChips();
      });
      chip.append(label, rm);
      container.appendChild(chip);
    }
  }

  async function pickAndAddFolder(textareaId, updateChips) {
    try {
      const chosen = await invoke("cmd_pick_folder", { title: "Select folder to organize" });
      if (!chosen) return;
      const area = $(textareaId);
      if (!area) return;
      const next = normalizeRootList([...(area.value || "").split(/\r?\n/), chosen]);
      area.value = next.join("\n");
      if (updateChips) renderRouterChips();
    } catch (e) {
      showToast(String(e), true);
    }
  }

  async function pickTargetFolder(inputId) {
    try {
      const chosen = await invoke("cmd_pick_folder", { title: "Select destination folder for organized files" });
      if (!chosen) return;
      const input = $(inputId);
      if (input) input.value = chosen;
      if (inputId === "router-target") syncRouterTargetClearBtn();
    } catch (e) {
      showToast(String(e), true);
    }
  }

  function syncRouterTargetClearBtn() {
    const input = $("router-target");
    const btn = $("btn-router-clear-target");
    if (!input || !btn) return;
    btn.classList.toggle("hidden", !input.value.trim());
  }

  function isAutoDerivedTarget(roots, target) {
    if (!target) return true;
    const auto = deriveAutoTarget(roots);
    return !!auto && auto.toLowerCase() === String(target).trim().toLowerCase();
  }

  function updateRouterSummary(config) {
    const badgeEl = $("router-scope-badge");
    const previewEl = $("router-path-preview");
    const rootsInput = $("router-roots");
    const targetInput = $("router-target");
    const roots = (config && Array.isArray(config.roots)) ? config.roots : [];
    const target = (config && config.target_root) ? config.target_root : "";
    if (rootsInput && document.activeElement !== rootsInput) {
      rootsInput.value = roots.join("\n");
    }
    if (targetInput && document.activeElement !== targetInput) {
      targetInput.value = isAutoDerivedTarget(roots, target) ? "" : target;
    }
    syncRouterTargetClearBtn();
    renderRouterChips();
    const isWindowScope = roots.length >= 4;
    if (badgeEl) {
      if (roots.length === 0 || !target) badgeEl.textContent = "unconfigured";
      else if (isWindowScope) badgeEl.textContent = "entire window";
      else badgeEl.textContent = roots.length === 1 ? "folder" : `${roots.length} folders`;
    }
    if (previewEl) {
      if (roots.length === 0 || !target) {
        previewEl.textContent = "";
      } else if (roots.length === 1 && roots[0].toLowerCase() === target.toLowerCase()) {
        const srcName = pathBasename(roots[0]);
        previewEl.textContent = `${srcName} (in-place)`;
        previewEl.title = `Organizing inside ${roots[0]}`;
      } else {
        const srcName = pathBasename(roots[0]);
        const dstName = pathBasename(target);
        const srcLabel = roots.length === 1 ? srcName : `${srcName} (+${roots.length - 1})`;
        previewEl.textContent = `${srcLabel} → ${dstName}`;
        previewEl.title = `${roots.join(", ")} → ${target}`;
      }
    }
    const folderBtn = $("btn-scope-folder");
    const windowBtn = $("btn-scope-window");
    if (folderBtn) folderBtn.classList.toggle("active", !isWindowScope);
    if (windowBtn) windowBtn.classList.toggle("active", isWindowScope);
  }

  function toggleFileRouter(forceOpen) {
    const drawer = $("file-router-drawer");
    const btn = $("btn-file-router");
    if (!drawer || !btn) return;
    const isOpen = !drawer.classList.contains("hidden");
    const nextOpen = typeof forceOpen === "boolean" ? forceOpen : !isOpen;
    drawer.classList.toggle("hidden", !nextOpen);
    btn.setAttribute("aria-expanded", String(nextOpen));
    if (nextOpen) {
      updateRouterSummary(state.organizer.overviewData && state.organizer.overviewData.config);
      if (motionOk()) {
        gsap.fromTo(
          drawer,
          { autoAlpha: 0, y: -8 },
          { autoAlpha: 1, y: 0, duration: 0.2, ease: "power2.out", clearProps: "opacity,visibility,transform" },
        );
      }
    }
  }

  async function applyRouterScopePreset(scope) {
    const folderBtn = $("btn-scope-folder");
    const windowBtn = $("btn-scope-window");
    if (folderBtn) folderBtn.classList.toggle("active", scope === "folder");
    if (windowBtn) windowBtn.classList.toggle("active", scope === "window");
    const rootsInput = $("router-roots");
    const targetInput = $("router-target");
    if (!rootsInput) return;
    if (scope === "window") {
      try {
        const info = await invoke("cmd_safe_user_folders");
        const safeRoots = normalizeRootList((info && info.roots) || []);
        if (safeRoots.length === 0) {
          showToast("No safe user folders detected automatically. Click + add folder to choose.", true);
          return;
        }
        rootsInput.value = safeRoots.join("\n");
        renderRouterChips();
      } catch (e) {
        showToast(String(e), true);
      }
    } else {
      renderRouterChips();
    }
  }

  function switchSection(name) {
    const topHomeBtn = $("btn-top-home");
    if (topHomeBtn) topHomeBtn.classList.toggle("hidden", name === "overview");
    const topSettingsBtn = $("btn-top-settings");
    if (topSettingsBtn) topSettingsBtn.classList.toggle("is-active", name === "settings");
    toggleFileRouter(false);
    document.querySelectorAll(".nav-btn").forEach((b) => {
      const active = b.dataset.section === name;
      b.classList.toggle("active", active);
      if (active) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    });
    const next = $(`section-${name}`);
    document.querySelectorAll(".section-panel").forEach((p) => {
      const active = p === next;
      if (!active && p.classList.contains("active")) {
        if (hasGsap) {
          gsap.killTweensOf(p);
          clearInlineMotion(p);
        } else {
          p.style.removeProperty("opacity");
          p.style.removeProperty("visibility");
          p.style.removeProperty("transform");
          p.style.removeProperty("clipPath");
        }
      }
      p.classList.toggle("active", active);
    });
    positionNavIndicator(true);
    animatePanelIn(next);
    if (name === "overview") {
      if (!state.organizer.busy) loadOverview();
    }
    if (name === "inventory") loadInventory();
    if (name === "projects") loadProjects();
    if (name === "graph") loadGraph();
    if (name === "plan") loadPlans();
    if (name === "history") loadHistory();
    if (name === "settings") loadSettings();
  }

  async function loadOverview() {
    if (state.organizer.busy) return;
    return runLoader("Loading overview...", async () => {
      const data = await invoke("cmd_overview");
      state.organizer.overviewData = data;
      setStatNumber($("stat-files"), data.total_files || 0);
      $("stat-bytes").textContent = fmtBytes(data.total_bytes || 0);
      setStatNumber($("stat-projects"), data.projects || 0);
      $("stat-edges").textContent = `${data.dependency_edges || 0} edges (${data.unresolved_edges || 0} unresolved)`;
      setStatNumber($("stat-review"), data.review_queued || 0);

      if (data.latest_plan) {
        $("stat-plan-status").textContent = data.latest_plan.status;
        $("stat-plan-id").textContent = data.latest_plan.id;
      } else {
        $("stat-plan-status").textContent = "None";
        $("stat-plan-id").textContent = "Run analysis to build a plan";
      }

      const recovery = (data.status && data.status.recovery_required) || [];
      state.recoveryActive = recovery.length > 0;
      const banner = $("recovery-banner");
      if (state.recoveryActive) {
        const wasHidden = banner.classList.contains("hidden");
        banner.classList.remove("hidden");
        $("recovery-banner-text").textContent =
          `${recovery.length} transaction(s) in recovery state (${recovery.map((r) => `${r.id}: ${r.state}`).join(", ")}).`;
        if (wasHidden && motionOk()) {
          gsap.fromTo(banner, { autoAlpha: 0, y: -10 }, {
            autoAlpha: 1,
            y: 0,
            duration: 0.3,
            ease: "power2.out",
            overwrite: "auto",
            clearProps: "opacity,visibility,transform",
          });
        }
      } else {
        banner.classList.add("hidden");
      }

      const breakdown = $("overview-status-breakdown");
      breakdown.innerHTML = "";
      const counts = data.status_counts || {};
      const entries = Object.entries(counts);
      if (entries.length === 0) {
        const div = document.createElement("div");
        div.textContent = "No scan data yet. Configure folders in Settings and run analysis.";
        breakdown.appendChild(div);
      } else {
        for (const [k, v] of entries) {
          const row = document.createElement("div");
          row.appendChild(badge(k, statusKind(k)));
          const val = document.createElement("strong");
          val.textContent = String(v);
          row.appendChild(val);
          breakdown.appendChild(row);
        }
      }

      const env = $("overview-env");
      env.innerHTML = "";
      for (const d of data.drives || []) {
        const row = document.createElement("div");
        const k = document.createElement("span");
        k.textContent = `Drive ${d.root}`;
        const v = document.createElement("span");
        v.textContent = `${fmtBytes(d.free_bytes)} free of ${fmtBytes(d.total_bytes)}`;
        row.append(k, v);
        env.appendChild(row);
      }
      const olRow = document.createElement("div");
      const olK = document.createElement("span");
      olK.textContent = "Local Ollama";
      const olV = document.createElement("span");
      olV.textContent = data.ollama && data.ollama.reachable
        ? `Reachable (${(data.ollama.models || []).length} models)`
        : "Not running (Tier 1/2 rules active)";
      olRow.append(olK, olV);
      env.appendChild(olRow);

      if (data.gpu) {
        const gRow = document.createElement("div");
        const gK = document.createElement("span");
        gK.textContent = "GPU";
        const gV = document.createElement("span");
        gV.textContent = `${data.gpu.name} (${data.gpu.memory_total})`;
        gRow.append(gK, gV);
        env.appendChild(gRow);
      }

      let plan = null;
      if (data.latest_plan && data.latest_plan.id) {
        try {
          plan = await fetchPlanDetail(data.latest_plan.id);
        } catch (_) {
          plan = null;
        }
      }
      if (!state.organizer.result) {
        try {
          await hydrateLastOutcome(data);
        } catch (_) {
          // Best-effort hydration only.
        }
      }
      renderOrganizerHome(data, plan);
    });
  }

  async function loadInventory() {
    return runLoader("Loading inventory...", async () => {
      const res = await invoke("cmd_inventory_page", {
        offset: state.invOffset,
        limit: state.invLimit,
        statusFilter: $("inv-status").value,
        search: $("inv-search").value,
      });
      state.invTotal = res.total || 0;
      const tbody = $("inv-tbody");
      tbody.innerHTML = "";
      const items = res.items || [];
      for (const item of items) {
        const tr = document.createElement("tr");
        const tdName = document.createElement("td");
        tdName.textContent = item.name;
        const tdStatus = document.createElement("td");
        tdStatus.appendChild(badge(humanStatus(item.status), statusKind(item.status)));
        tdStatus.title = item.status || "";
        const tdCat = document.createElement("td");
        tdCat.textContent = item.category
          ? (item.subcategory ? `${item.category}/${item.subcategory}` : item.category)
          : "—";
        const tdRule = document.createElement("td");
        tdRule.className = "mono";
        tdRule.textContent = item.rule_id || "—";
        const tdSize = document.createElement("td");
        tdSize.textContent = fmtBytes(item.size);
        const tdPath = document.createElement("td");
        tdPath.className = "wrap-mono";
        tdPath.textContent = item.path;
        tr.append(tdName, tdStatus, tdCat, tdRule, tdSize, tdPath);
        tbody.appendChild(tr);
      }
      if (items.length === 0) {
        appendEmptyRow(tbody, 6, "No files match this view. Configure scan roots in Settings and run analysis.");
      }
      animateRows(tbody);
      const start = state.invTotal === 0 ? 0 : state.invOffset + 1;
      const end = Math.min(state.invOffset + state.invLimit, state.invTotal);
      $("inv-page-info").textContent = `${start}–${end} of ${state.invTotal}`;
      $("inv-prev").disabled = state.invOffset === 0;
      $("inv-next").disabled = end >= state.invTotal;
    });
  }

  async function loadProjects() {
    return runLoader("Loading projects...", async () => {
      const res = await invoke("cmd_projects_list");
      const tbody = $("projects-tbody");
      tbody.innerHTML = "";
      const projects = res.projects || [];
      for (const p of projects) {
        const tr = document.createElement("tr");
        const tdKind = document.createElement("td");
        tdKind.appendChild(badge(p.kind, "info"));
        const tdMarker = document.createElement("td");
        tdMarker.className = "mono";
        tdMarker.textContent = p.marker;
        const tdMem = document.createElement("td");
        tdMem.textContent = String(p.member_count || 0);
        const tdConf = document.createElement("td");
        tdConf.textContent = `${Math.round((p.confidence || 0) * 100)}%`;
        const tdBlind = document.createElement("td");
        const spots = p.blind_spots || [];
        if (spots.length === 0) {
          tdBlind.appendChild(badge("none", "safe"));
        } else {
          for (const s of spots) {
            tdBlind.appendChild(badge(s, "warn"));
            tdBlind.append(" ");
          }
        }
        const tdRoot = document.createElement("td");
        tdRoot.className = "wrap-mono";
        tdRoot.textContent = p.root_path;
        tr.append(tdKind, tdMarker, tdMem, tdConf, tdBlind, tdRoot);
        tbody.appendChild(tr);
      }
      if (projects.length === 0) {
        appendEmptyRow(tbody, 6, "No projects detected yet. Run analysis to scan your folders.");
      }
      animateRows(tbody);
    });
  }

  async function loadGraph() {
    return runLoader("Loading graph...", async () => {
      const res = await invoke("cmd_dependency_graph", { maxNodes: 2000 });
      const nodes = res.nodes || [];
      const edges = res.edges || [];
      $("graph-meta").textContent = res.capped
        ? `Capped at ${res.max_nodes} nodes (table fallback active; ${res.total_edges} total edges)`
        : `${nodes.length} nodes, ${edges.length} edges`;

      const svg = $("graph-svg");
      svg.innerHTML = "";
      const wrap = $("graph-canvas-wrap");
      if (nodes.length === 0 || res.capped || nodes.length > 60) {
        wrap.classList.toggle("hidden", nodes.length === 0 || res.capped);
      } else {
        wrap.classList.remove("hidden");
        const w = 900;
        const h = 340;
        svg.setAttribute("viewBox", `0 0 ${w} ${h}`);
        const pos = new Map();
        const cx = w / 2;
        const cy = h / 2;
        const r = Math.min(w, h) * 0.38;
        nodes.forEach((n, idx) => {
          const angle = (2 * Math.PI * idx) / Math.max(nodes.length, 1);
          pos.set(n.id, { x: cx + r * Math.cos(angle), y: cy + r * Math.sin(angle) });
        });
        for (const e of edges) {
          const a = pos.get(e.src);
          const b = pos.get(e.dst);
          if (!a || !b) continue;
          const line = document.createElementNS("http://www.w3.org/2000/svg", "line");
          line.setAttribute("x1", a.x);
          line.setAttribute("y1", a.y);
          line.setAttribute("x2", b.x);
          line.setAttribute("y2", b.y);
          line.setAttribute("stroke", e.resolved ? "#c8f56a" : "#ffc857");
          line.setAttribute("stroke-width", "1.5");
          svg.appendChild(line);
        }
        for (const n of nodes) {
          const p = pos.get(n.id);
          const c = document.createElementNS("http://www.w3.org/2000/svg", "circle");
          c.setAttribute("cx", p.x);
          c.setAttribute("cy", p.y);
          c.setAttribute("r", "6");
          c.setAttribute("fill", "#c8f56a");
          svg.appendChild(c);
          const t = document.createElementNS("http://www.w3.org/2000/svg", "text");
          t.setAttribute("x", p.x + 9);
          t.setAttribute("y", p.y + 4);
          t.setAttribute("fill", "#eef4e9");
          t.setAttribute("font-size", "11");
          t.textContent = n.label;
          svg.appendChild(t);
        }
        const drawables = svg.querySelectorAll("line, circle, text");
        if (drawables.length > 0 && motionOk()) {
          gsap.fromTo(drawables, { autoAlpha: 0 }, {
            autoAlpha: 1,
            duration: 0.25,
            ease: "power1.out",
            stagger: 0.004,
            overwrite: "auto",
            clearProps: "opacity,visibility",
          });
        }
      }

      const tbody = $("graph-tbody");
      tbody.innerHTML = "";
      for (const e of edges) {
        const tr = document.createElement("tr");
        const tdS = document.createElement("td");
        tdS.className = "wrap-mono";
        tdS.textContent = e.src;
        const tdD = document.createElement("td");
        tdD.className = "wrap-mono";
        tdD.textContent = e.dst || "(unresolved)";
        const tdK = document.createElement("td");
        tdK.textContent = e.kind;
        const tdA = document.createElement("td");
        tdA.className = "mono";
        tdA.textContent = e.adapter;
        const tdR = document.createElement("td");
        tdR.appendChild(badge(e.resolved ? "resolved" : "unresolved", e.resolved ? "safe" : "warn"));
        tr.append(tdS, tdD, tdK, tdA, tdR);
        tbody.appendChild(tr);
      }
      if (edges.length === 0) {
        appendEmptyRow(tbody, 5, "No dependency edges found.");
      }
      animateRows(tbody);
    });
  }

  async function loadPlans() {
    return runLoader("Loading plans...", async () => {
      const plans = await invoke("cmd_plans_list");
      const sel = $("plan-select");
      sel.innerHTML = "";
      for (const p of plans || []) {
        const opt = document.createElement("option");
        opt.value = p.id;
        opt.textContent = `${p.id} (${humanTxState(p.status)})`;
        sel.appendChild(opt);
      }
      if (plans && plans.length > 0) {
        await loadPlanDetail(plans[0].id);
      } else {
        state.currentPlan = null;
        $("plan-summary-bar").textContent = "No plan yet. Click Organize Files on Overview.";
        const tbody = $("plan-items-tbody");
        tbody.innerHTML = "";
        appendEmptyRow(tbody, 6, "No items in this plan.");
        renderPlanOutcomes(null);
      }
      await loadReviewQueue();
    });
  }

  async function loadPlanDetail(planId) {
    const plan = await fetchPlanDetail(planId);
    state.currentPlan = plan;
    renderPlanSummary(plan);
    renderPlanOutcomes(plan);
    const tbody = $("plan-items-tbody");
    tbody.innerHTML = "";
    const items = plan.items || [];
    for (const item of items) {
      const tr = document.createElement("tr");
      const tdAct = document.createElement("td");
      tdAct.appendChild(badge(item.action, statusKind(item.action)));
      const tdRisk = document.createElement("td");
      tdRisk.appendChild(badge(item.risk, statusKind(item.risk)));
      const tdCat = document.createElement("td");
      tdCat.textContent = item.category || "—";
      const tdRule = document.createElement("td");
      tdRule.className = "mono";
      tdRule.textContent = item.rule_id || "—";
      const tdSrc = document.createElement("td");
      tdSrc.className = "wrap-mono";
      tdSrc.textContent = item.src_path;
      const tdDst = document.createElement("td");
      tdDst.className = "wrap-mono";
      tdDst.textContent = item.dst_path || "—";
      tr.append(tdAct, tdRisk, tdCat, tdRule, tdSrc, tdDst);
      tbody.appendChild(tr);
    }
    if (items.length === 0) {
      appendEmptyRow(tbody, 6, "No items in this plan.");
    }
    animateRows(tbody);
  }

  function renderPlanSummary(plan) {
    const bar = $("plan-summary-bar");
    if (!bar) return;
    bar.innerHTML = "";
    if (!plan) {
      bar.textContent = "No plan yet. Click Organize Files on Overview.";
      return;
    }
    bar.append(badge(humanTxState(plan.status), statusKind(plan.status)));
    const counts = (plan.summary && plan.summary.counts) || {};
    const cnt = document.createElement("span");
    cnt.textContent = `${counts.MOVE || 0} move(s) • ${counts.PROTECT || 0} kept untouched • ${counts.REVIEW || 0} need review • ${counts.DUPLICATE || 0} duplicates`;
    const hashSpan = document.createElement("span");
    hashSpan.className = "mono";
    hashSpan.style.wordBreak = "break-all";
    hashSpan.textContent = `Hash: ${plan.plan_hash || "—"}`;
    bar.append(cnt, hashSpan);
  }

  function renderPlanOutcomes(plan) {
    const container = $("plan-outcomes");
    if (!container) return;
    container.textContent = "";
    const items = (plan && plan.items) || [];
    if (items.length === 0) {
      const empty = document.createElement("div");
      empty.className = "muted-small";
      empty.textContent = plan
        ? "No items in this plan."
        : "No plan yet. Run Organize Files to scan and review.";
      container.appendChild(empty);
      return;
    }
    const groups = [
      { key: "move", title: "Will move", match: (it) => it.action === "MOVE" },
      { key: "keep", title: "Stayed untouched", match: (it) => it.action === "PROTECT" },
      { key: "review", title: "Needs your review", match: (it) => it.action === "REVIEW" },
      { key: "duplicate", title: "Duplicates — not moved", match: (it) => it.action === "DUPLICATE" },
    ];
    for (const group of groups) {
      const groupItems = items.filter(group.match);
      if (groupItems.length === 0) continue;
      const groupEl = document.createElement("div");
      groupEl.className = `plan-group plan-group-${group.key}`;
      const title = document.createElement("h3");
      title.className = "plan-group-title";
      title.textContent = `${group.title} (${groupItems.length})`;
      groupEl.appendChild(title);
      for (const item of groupItems) {
        const out = outcomeForItem(item);
        const row = document.createElement("div");
        row.className = `plan-outcome is-${out.kind}`;
        const line = document.createElement("div");
        line.className = "plan-outcome-line";
        const marker = document.createElement("span");
        marker.className = "outcome-marker";
        marker.textContent = out.marker;
        const text = document.createElement("span");
        text.className = "outcome-text";
        text.textContent = out.text;
        line.append(marker, text);
        row.appendChild(line);
        const pathLine = document.createElement("div");
        pathLine.className = "plan-outcome-path";
        pathLine.textContent =
          item.action === "MOVE" && item.dst_path
            ? `${item.src_path} → ${item.dst_path}`
            : item.src_path || "";
        row.appendChild(pathLine);
        const detail = document.createElement("div");
        detail.className = "plan-outcome-detail";
        detail.textContent = `Risk ${item.risk || "—"} • Rule ${item.rule_id || "—"}${item.category ? ` • ${item.category}` : ""}`;
        row.appendChild(detail);
        groupEl.appendChild(row);
      }
      container.appendChild(groupEl);
    }
  }

  async function loadReviewQueue() {
    const rows = await invoke("cmd_review_list");
    const tbody = $("review-tbody");
    tbody.innerHTML = "";
    const cats = ["Documents", "Photos", "Videos", "Audio", "Archives", "Installers", "CodeSnippets", "Fonts", "Datasets"];
    let count = 0;
    for (const r of rows || []) {
      if (r.state !== "QUEUED") continue;
      count++;
      const tr = document.createElement("tr");
      const tdId = document.createElement("td");
      tdId.textContent = String(r.file_id);
      const tdReason = document.createElement("td");
      tdReason.className = "mono";
      tdReason.textContent = r.reason_code;
      const tdPath = document.createElement("td");
      tdPath.className = "wrap-mono";
      tdPath.textContent = r.path;
      const tdAction = document.createElement("td");
      const sel = document.createElement("select");
      for (const c of cats) {
        const opt = document.createElement("option");
        opt.value = c;
        opt.textContent = c;
        sel.appendChild(opt);
      }
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn";
      btn.textContent = "Resolve";
      btn.addEventListener("click", async () => {
        try {
          await invoke("cmd_review_resolve", { fileId: r.file_id, category: sel.value, subcategory: null });
          showToast(`Resolved file #${r.file_id} as ${sel.value}. Rebuild plan to include it.`);
          await loadReviewQueue();
        } catch (e) {
          showToast(String(e), true);
        }
      });
      tdAction.append(sel, " ", btn);
      tr.append(tdId, tdReason, tdPath, tdAction);
      tbody.appendChild(tr);
    }
    if (count === 0) {
      appendEmptyRow(tbody, 4, "Nothing needs manual review.");
    }
    animateRows(tbody);
  }

  async function loadHistory() {
    return runLoader("Loading history...", async () => {
      const txs = await invoke("cmd_history");
      const tbody = $("history-tbody");
      tbody.innerHTML = "";
      for (const tx of txs || []) {
        const tr = document.createElement("tr");
        const tdId = document.createElement("td");
        tdId.className = "mono";
        tdId.textContent = tx.id;
        const tdPlan = document.createElement("td");
        tdPlan.className = "mono";
        tdPlan.textContent = tx.plan_id;
        const tdState = document.createElement("td");
        tdState.appendChild(badge(humanTxState(tx.state), statusKind(tx.state)));
        tdState.title = tx.state || "";
        const tdStart = document.createElement("td");
        tdStart.textContent = tx.started_at;
        const tdBtns = document.createElement("td");

        const btnInspect = document.createElement("button");
        btnInspect.type = "button";
        btnInspect.className = "btn";
        btnInspect.textContent = "Inspect";
        btnInspect.addEventListener("click", () => inspectTx(tx.id));

        const btnVerify = document.createElement("button");
        btnVerify.type = "button";
        btnVerify.className = "btn";
        btnVerify.textContent = "Verify";
        btnVerify.addEventListener("click", async () => {
          try {
            const res = await invoke("cmd_verify_tx", { txId: tx.id });
            showToast(`Verified ${tx.id}: ${res.state}`);
            await loadHistory();
            await loadOverview();
          } catch (e) {
            showToast(String(e), true);
          }
        });

        const btnRollback = document.createElement("button");
        btnRollback.type = "button";
        btnRollback.className = "btn btn-danger";
        btnRollback.textContent = "Rollback";
        btnRollback.disabled = tx.state === "ROLLED_BACK";
        btnRollback.addEventListener("click", async () => {
          if (!confirm(`Roll back transaction ${tx.id}? This reverses verified moves.`)) return;
          try {
            const res = await invoke("cmd_rollback_tx", { txId: tx.id, execute: true });
            showToast(`Rollback ${tx.id}: ${res.state}`);
            await loadHistory();
            await loadOverview();
          } catch (e) {
            showToast(String(e), true);
          }
        });

        tdBtns.append(btnInspect, " ", btnVerify, " ", btnRollback);
        tr.append(tdId, tdPlan, tdState, tdStart, tdBtns);
        tbody.appendChild(tr);
      }
      if (!txs || txs.length === 0) {
        appendEmptyRow(tbody, 5, "No transactions yet. Executed moves will be journaled here.");
      }
      animateRows(tbody);
    });
  }

  async function inspectTx(txId) {
    try {
      const res = await invoke("cmd_tx_status", { txId });
      $("tx-detail-panel").classList.remove("hidden");
      $("tx-detail-id").textContent = txId;
      const tbody = $("tx-ops-tbody");
      tbody.innerHTML = "";
      const ops = res.operations || [];
      for (const op of ops) {
        const tr = document.createElement("tr");
        const tdSeq = document.createElement("td");
        tdSeq.textContent = String(op.seq);
        const tdType = document.createElement("td");
        tdType.className = "mono";
        tdType.textContent = op.op_type;
        const tdState = document.createElement("td");
        const opLabel = operationLabel(op.state, op.op_type);
        tdState.appendChild(badge(opLabel.text, statusKind(op.state)));
        tdState.title = op.state || "";
        const tdSrc = document.createElement("td");
        tdSrc.className = "wrap-mono";
        tdSrc.textContent = op.src_path;
        const tdDst = document.createElement("td");
        tdDst.className = "wrap-mono";
        tdDst.textContent = op.dst_path;
        tr.append(tdSeq, tdType, tdState, tdSrc, tdDst);
        tbody.appendChild(tr);
      }
      if (ops.length === 0) {
        appendEmptyRow(tbody, 5, "No operations recorded.");
      }
      animateRows(tbody);
    } catch (e) {
      showToast(String(e), true);
    }
  }

  async function loadSettings() {
    return runLoader("Loading settings...", async () => {
      const [ov, models] = await Promise.all([
        state.organizer.busy && state.organizer.overviewData
          ? Promise.resolve(state.organizer.overviewData)
          : invoke("cmd_overview"),
        invoke("cmd_models_list"),
      ]);
      if (ov.config) {
        $("set-roots").value = (ov.config.roots || []).join("\n");
        $("set-target").value = ov.config.target_root || "";
      }
      const sel = $("set-ai-model");
      sel.innerHTML = "";
      const list = (models && models.models && models.models.length > 0)
        ? models.models
        : [models.default_model || "qwen3.5:9b"];
      for (const m of list) {
        const opt = document.createElement("option");
        opt.value = m;
        opt.textContent = m;
        sel.appendChild(opt);
      }
    });
  }

  function renderOrganizerResult(kind, title, detail, actionSection) {
    const resultEl = $("org-result");
    if (!resultEl) return;
    const safeKind = ["success", "error", "warn", "neutral"].includes(kind) ? kind : "neutral";
    resultEl.classList.remove("hidden", "is-success", "is-error", "is-warn", "is-neutral");
    resultEl.classList.add(`is-${safeKind}`);
    $("org-result-title").textContent = title || "";
    $("org-result-detail").textContent = detail || "";
    const actionBtn = $("org-result-action");
    if (actionBtn) {
      if (actionSection) {
        actionBtn.classList.remove("hidden");
        actionBtn.textContent =
          actionSection === "history"
            ? "Open Execution History"
            : actionSection === "plan"
              ? "Review plan"
              : "Open details";
        actionBtn.onclick = () => switchSection(actionSection);
      } else {
        actionBtn.classList.add("hidden");
        actionBtn.onclick = null;
      }
    }
    state.organizer.result = { kind: safeKind, title, detail, actionSection };
  }

  function renderOrganizerHome(data, plan) {
    const org = state.organizer;
    if (data) {
      org.overviewData = data;
      org.hasConfig = !!data.config;
    }
    const hasConfig = org.hasConfig;
    const recovery = state.recoveryActive;
    let headline;
    let subcopy;
    if (org.busy) {
      if (org.phase === "preparing") {
        headline = "Scanning files…";
        subcopy = "Checking projects and what is safe to move.";
      } else if (org.phase === "awaiting-confirm") {
        headline = "Review and confirm";
        subcopy = "Check the plan below, then confirm if you want to move files.";
      } else {
        headline = "Moving files…";
        subcopy = "Watch each file below — nothing is reported moved until verified.";
      }
    } else if (recovery) {
      headline = "Needs attention";
      subcopy = "Review the unfinished move before organizing again.";
    } else if (!hasConfig) {
      headline = "Needs setup";
      subcopy = "Set up folders to organize your files.";
    } else if (org.result && org.result.kind === "success" && plan && plan.status === "COMPLETED") {
      headline = "Done";
      subcopy = "Your last organize run finished.";
    } else if (plan && plan.status === "READY") {
      headline = "Plan ready";
      subcopy = "Review what will happen, or run Organize Files to scan again.";
    } else {
      headline = "Ready to organize";
      subcopy = "Scans, checks what is safe, and shows you the plan first.";
    }
    $("org-headline").textContent = headline;
    $("org-subcopy").textContent = subcopy;
    const heroStatus = $("tui-hero-status");
    if (heroStatus) {
      const showStatus = org.busy || recovery || !hasConfig;
      heroStatus.classList.toggle("hidden", !showStatus);
    }
    updateRouterSummary(org.overviewData && org.overviewData.config);
    const btn = $("btn-organize");
    if (btn) {
      btn.textContent = hasConfig ? "organize" : "set up router";
      btn.disabled = org.busy || recovery;
      btn.classList.toggle("hidden", recovery);
    }
    const recoveryBtn = $("btn-org-recovery");
    if (recoveryBtn) recoveryBtn.classList.toggle("hidden", !recovery);
    const counts = plan && plan.summary && plan.summary.counts ? plan.summary.counts : null;
    const fmtCount = (value) => (counts ? String(Number(value || 0)) : "—");
    $("org-stat-move").textContent = fmtCount(counts && counts.MOVE);
    $("org-stat-keep").textContent = fmtCount(counts && counts.PROTECT);
    $("org-stat-review").textContent = fmtCount(counts && counts.REVIEW);
    $("org-stat-duplicate").textContent = fmtCount(counts && counts.DUPLICATE);
    $("org-stat-move-label").textContent = plan && plan.status === "COMPLETED" ? "Moved" : "Will move";
    const techDrawer = $("overview-technical");
    const summaryLabel = $("overview-summary-label");
    if (techDrawer) {
      const showSummary = !org.busy && !!org.result && !!counts;
      techDrawer.classList.toggle("hidden", !showSummary);
      if (summaryLabel && counts) {
        const mv = Number(counts.MOVE || 0);
        const kp = Number(counts.PROTECT || 0);
        const rv = Number(counts.REVIEW || 0);
        const dp = Number(counts.DUPLICATE || 0);
        const mvWord = plan && plan.status === "COMPLETED" ? "moved" : "ready";
        summaryLabel.textContent = `${mv} ${mvWord} · ${kp} kept · ${rv} review${dp > 0 ? ` · ${dp} dup` : ""}`;
      }
    }
    const list = $("org-kept-list");
    if (list) {
      list.textContent = "";
      const kept = plan ? (plan.items || []).filter((item) => item.action === "PROTECT") : [];
      if (!plan) {
        const hint = document.createElement("div");
        hint.className = "muted-small";
        hint.textContent = "No plan yet — click Organize Files to see what stays untouched.";
        list.appendChild(hint);
      } else if (kept.length === 0) {
        const hint = document.createElement("div");
        hint.className = "muted-small";
        hint.textContent = "No protected files in this plan.";
        list.appendChild(hint);
      } else {
        for (const item of kept.slice(0, 6)) {
          const out = outcomeForItem(item);
          const row = document.createElement("div");
          row.className = "org-kept-item";
          const marker = document.createElement("span");
          marker.className = "outcome-marker";
          marker.textContent = out.marker;
          const text = document.createElement("span");
          text.className = "outcome-text";
          text.textContent = out.text;
          const path = document.createElement("span");
          path.className = "outcome-path";
          path.textContent = item.src_path || "";
          row.append(marker, text, path);
          list.appendChild(row);
        }
        if (kept.length > 6) {
          const more = document.createElement("div");
          more.className = "muted-small";
          more.textContent = `… and ${kept.length - 6} more kept files in Organization Plan.`;
          list.appendChild(more);
        }
      }
    }
  }

  async function hydrateLastOutcome(data) {
    const org = state.organizer;
    if (!data || !data.latest_plan || org.busy || org.result) return;
    const planRef = data.latest_plan;
    let txs;
    try {
      txs = await invoke("cmd_history");
    } catch (_) {
      return;
    }
    const tx = (Array.isArray(txs) ? txs : []).find((t) => t.plan_id === planRef.id);
    if (!tx) {
      if (planRef.status === "READY") {
        renderOrganizerResult(
          "neutral",
          "Plan ready",
          "Click Organize Files to scan again and review what will move.",
          "plan",
        );
      } else if (planRef.status === "COMPLETED") {
        renderOrganizerResult(
          "success",
          "Last run: Nothing needed to move",
          "The last plan completed with no moves.",
          null,
        );
      }
      return;
    }
    let progress;
    try {
      progress = await invoke("cmd_tx_progress", { txId: tx.id });
    } catch (_) {
      return;
    }
    const progressState = (progress && progress.state) || tx.state;
    const ops = (progress && progress.operations) || [];
    const verified = ops.filter((op) => op.state === "VERIFIED").length;
    if (progressState === "COMMITTED") {
      if (verified === 0) {
        renderOrganizerResult("success", "Last run: Nothing needed to move", "No files were moved.", null);
      } else {
        renderOrganizerResult(
          "success",
          `Last run: Moved ${verified} files`,
          `Transaction ${tx.id} finished and verified.`,
          "history",
        );
      }
    } else if (progressState === "ROLLED_BACK") {
      renderOrganizerResult("neutral", "Last run: Restored", `Transaction ${tx.id} was rolled back.`, "history");
    } else if (
      ["ROLLBACK_REQUIRED", "PARTIAL_ROLLBACK", "ROLLING_BACK", "ABORTED", "OPEN", "EXECUTING", "VERIFIED"].includes(
        progressState,
      )
    ) {
      renderOrganizerResult(
        "warn",
        "Last run needs attention",
        `Transaction ${tx.id} is in state ${progressState}.`,
        "history",
      );
    } else {
      renderOrganizerResult(
        "neutral",
        `Last run: ${humanTxState(progressState)}`,
        `Transaction ${tx.id} state: ${progressState}.`,
        "history",
      );
    }
  }

  let livePipeTimeline = null;
  const liveVisualState = {
    slots: [],
    buckets: new Map(),
    total: 0,
  };

  function pathBasename(p) {
    const clean = String(p || "").replace(/[\\/]+$/, "");
    const idx = Math.max(clean.lastIndexOf("\\"), clean.lastIndexOf("/"));
    return idx >= 0 ? clean.slice(idx + 1) : clean || "file";
  }

  function bucketNameForDestination(dstPath) {
    const clean = String(dstPath || "").replace(/[\\/]+$/, "");
    const parts = clean.split(/[\\/]+/).filter(Boolean);
    if (parts.length >= 2) return `${parts[parts.length - 2]}/`;
    return "Organized/";
  }

  function stopLivePipeAnimation() {
    if (livePipeTimeline) {
      livePipeTimeline.kill();
      livePipeTimeline = null;
    }
  }

  function initLiveMoveVisualizer(moves) {
    stopLivePipeAnimation();
    const stage = $("live-move-stage");
    const srcList = $("live-src-list");
    const pipeLanes = $("live-pipe-lanes");
    const dstBuckets = $("live-dst-buckets");
    const counter = $("live-move-counter");
    const list = Array.isArray(moves) ? moves : [];
    liveVisualState.slots = [];
    liveVisualState.buckets = new Map();
    liveVisualState.total = list.length;
    if (!stage || !srcList || !pipeLanes || !dstBuckets) return;
    stage.classList.toggle("hidden", list.length === 0);
    if (counter) counter.textContent = `0 / ${list.length} verified`;
    srcList.textContent = "";
    pipeLanes.textContent = "";
    dstBuckets.textContent = "";
    if (list.length === 0) return;

    const bucketOrder = [];
    for (const item of list) {
      const bName = bucketNameForDestination(item.dst_path);
      if (!liveVisualState.buckets.has(bName)) {
        liveVisualState.buckets.set(bName, { total: 0, done: 0, el: null, countEl: null });
        bucketOrder.push(bName);
      }
      liveVisualState.buckets.get(bName).total += 1;
    }

    for (const item of list.slice(0, 18)) {
      const slot = document.createElement("div");
      slot.className = "live-slot-item";
      const name = document.createElement("span");
      name.className = "live-slot-name";
      name.textContent = pathBasename(item.src_path);
      name.title = item.src_path || "";
      const tag = document.createElement("span");
      tag.className = "live-slot-tag";
      tag.textContent = "[..]";
      slot.append(name, tag);
      srcList.appendChild(slot);
      liveVisualState.slots.push({
        src: item.src_path || "",
        dst: item.dst_path || "",
        bucket: bucketNameForDestination(item.dst_path),
        el: slot,
        tagEl: tag,
        done: false,
      });
    }

    const laneCount = Math.min(4, Math.max(2, list.length));
    const packets = [];
    for (let i = 0; i < laneCount; i++) {
      const lane = document.createElement("div");
      lane.className = "live-pipe-lane";
      const track = document.createElement("div");
      track.className = "live-pipe-track";
      const pkt = document.createElement("span");
      pkt.className = "live-packet";
      pkt.textContent = i % 2 === 0 ? "▪▪▶" : "▓▒▶";
      lane.append(track, pkt);
      pipeLanes.appendChild(lane);
      packets.push({ lane, pkt });
    }

    for (const bName of bucketOrder) {
      const info = liveVisualState.buckets.get(bName);
      const row = document.createElement("div");
      row.className = "live-bucket";
      const name = document.createElement("span");
      name.className = "live-bucket-name";
      name.textContent = bName;
      const cnt = document.createElement("span");
      cnt.className = "live-bucket-count";
      cnt.textContent = `0/${info.total}`;
      row.append(name, cnt);
      dstBuckets.appendChild(row);
      info.el = row;
      info.countEl = cnt;
    }

    if (motionOk()) {
      const tl = gsap.timeline({ repeat: -1 });
      packets.forEach(({ lane, pkt }, idx) => {
        tl.fromTo(
          pkt,
          { x: -24, autoAlpha: 0.25 },
          {
            x: () => Math.max(80, lane.clientWidth + 16),
            autoAlpha: 1,
            duration: 1.05 + idx * 0.14,
            ease: "steps(10)",
          },
          idx * 0.22,
        );
      });
      livePipeTimeline = tl;
    }
  }

  function updateLiveMoveVisualizer(operations) {
    const ops = Array.isArray(operations) ? operations : [];
    if (liveVisualState.total === 0) return;
    const bySrc = new Map();
    for (const op of ops) {
      if (op && op.src_path) bySrc.set(op.src_path, op);
    }
    for (const info of liveVisualState.buckets.values()) {
      info.done = 0;
      if (info.el) info.el.classList.remove("is-receiving");
    }
    let verifiedTotal = 0;
    for (const op of ops) {
      if (op && op.state === "VERIFIED") {
        verifiedTotal += 1;
        const bName = bucketNameForDestination(op.dst_path);
        const info = liveVisualState.buckets.get(bName);
        if (info) {
          info.done += 1;
          if (info.el) info.el.classList.add("is-receiving");
        }
      }
    }
    for (const info of liveVisualState.buckets.values()) {
      if (info.countEl) info.countEl.textContent = `${info.done}/${info.total}`;
    }
    for (const slot of liveVisualState.slots) {
      const op = bySrc.get(slot.src);
      if (!op) continue;
      slot.el.classList.toggle("is-active", op.state === "IN_PROGRESS" || op.state === "APPLIED");
      slot.el.classList.toggle("is-done", op.state === "VERIFIED");
      if (slot.tagEl) {
        if (op.state === "VERIFIED") slot.tagEl.textContent = "[OK]";
        else if (op.state === "IN_PROGRESS" || op.state === "APPLIED") slot.tagEl.textContent = "[>>]";
        else if (op.state === "FAILED") slot.tagEl.textContent = "[!!]";
        else slot.tagEl.textContent = "[..]";
      }
    }
    const counter = $("live-move-counter");
    if (counter) counter.textContent = `${verifiedTotal} / ${liveVisualState.total} verified`;
  }

  function markLiveVisualizerComplete() {
    stopLivePipeAnimation();
    for (const info of liveVisualState.buckets.values()) {
      info.done = info.total;
      if (info.countEl) info.countEl.textContent = `${info.total}/${info.total}`;
      if (info.el) info.el.classList.remove("is-receiving");
    }
    for (const slot of liveVisualState.slots) {
      slot.el.classList.remove("is-active");
      slot.el.classList.add("is-done");
      if (slot.tagEl) slot.tagEl.textContent = "[OK]";
    }
    const counter = $("live-move-counter");
    if (counter) counter.textContent = `${liveVisualState.total} / ${liveVisualState.total} verified`;
  }

  function renderMovingRows(moves) {
    const org = state.organizer;
    const tbody = $("moving-tbody");
    const panel = $("moving-panel");
    const summary = $("moving-summary");
    org.movingRows = [];
    initLiveMoveVisualizer(moves);
    if (!tbody) return;
    tbody.innerHTML = "";
    const list = Array.isArray(moves) ? moves : [];
    if (panel) panel.classList.add("hidden");
    const logToggle = $("btn-toggle-move-log");
    if (logToggle) logToggle.textContent = "[ log ]";
    if (summary) summary.textContent = `0/${list.length} moved`;
    for (const item of list) {
      const tr = document.createElement("tr");
      const tdFile = document.createElement("td");
      tdFile.className = "wrap-mono";
      tdFile.textContent = item.src_path || "";
      const tdDst = document.createElement("td");
      tdDst.className = "wrap-mono";
      tdDst.textContent = item.dst_path || "—";
      const tdStatus = document.createElement("td");
      const statusEl = document.createElement("span");
      statusEl.className = "move-status is-waiting";
      statusEl.textContent = "Waiting";
      tdStatus.appendChild(statusEl);
      tr.append(tdFile, tdDst, tdStatus);
      tbody.appendChild(tr);
      org.movingRows.push({
        src: item.src_path || "",
        dst: item.dst_path || "",
        tr,
        statusEl,
        state: "PENDING",
      });
    }
    if (list.length === 0) appendEmptyRow(tbody, 3, "No moves planned.");
  }

  function updateMovingRows(operations) {
    const org = state.organizer;
    const rows = org.movingRows || [];
    const ops = Array.isArray(operations) ? operations : [];
    if (rows.length === 0) return;
    const bySrc = new Map();
    for (const op of ops) {
      if (op && op.src_path) bySrc.set(op.src_path, op);
    }
    rows.forEach((row, idx) => {
      const op = bySrc.get(row.src) || ops[idx];
      if (!op) return;
      const label = operationLabel(op.state, op.op_type);
      row.state = op.state || "PENDING";
      if (row.statusEl) {
        row.statusEl.textContent = label.text;
        row.statusEl.className = `move-status ${label.cls}`.trim();
      }
    });
    const verified = rows.filter((row) => row.state === "VERIFIED").length;
    const summary = $("moving-summary");
    if (summary) summary.textContent = `${verified}/${rows.length} moved`;
    updateLiveMoveVisualizer(ops);
  }

  function markMovingRowsMoved() {
    const rows = state.organizer.movingRows || [];
    for (const row of rows) {
      row.state = "VERIFIED";
      if (row.statusEl) {
        row.statusEl.textContent = "Moved";
        row.statusEl.className = "move-status is-done";
      }
    }
    const summary = $("moving-summary");
    if (summary) summary.textContent = `${rows.length}/${rows.length} moved`;
    markLiveVisualizerComplete();
  }

  function stopOrganizerPolling() {
    const org = state.organizer;
    if (org.progressTimer) {
      clearTimeout(org.progressTimer);
      org.progressTimer = 0;
    }
    org.progressInFlight = false;
  }

  function pollOrganizerProgress(plan, baselineIds) {
    stopOrganizerPolling();
    const org = state.organizer;
    const baseline = baselineIds instanceof Set ? baselineIds : new Set();
    const tick = async () => {
      if (!org.busy || org.phase !== "moving") return;
      if (!document.hidden && !org.progressInFlight) {
        org.progressInFlight = true;
        try {
          if (!org.txId) {
            const txs = await invoke("cmd_history");
            const found = (Array.isArray(txs) ? txs : []).find(
              (tx) => tx.plan_id === plan.id && !baseline.has(tx.id),
            );
            if (found) org.txId = found.id;
          }
          if (org.txId) {
            const progress = await invoke("cmd_tx_progress", { txId: org.txId });
            if (progress && Array.isArray(progress.operations)) {
              updateMovingRows(progress.operations);
            }
          }
        } catch (e) {
          org.pollError = String(e);
        } finally {
          org.progressInFlight = false;
        }
      }
      if (org.busy && org.phase === "moving") {
        org.progressTimer = setTimeout(tick, 400);
      }
    };
    org.progressTimer = setTimeout(tick, 400);
  }

  function openApprovalDialog(plan) {
    const p = plan || state.organizer.plan;
    if (!p) return;
    const counts = (p.summary && p.summary.counts) || {};
    const risks = { LOW: 0, MEDIUM: 0, HIGH: 0, BLOCKED: 0 };
    for (const item of p.items || []) {
      if (item.action === "MOVE" && risks[item.risk] !== undefined) risks[item.risk]++;
    }
    $("approval-plan-id").textContent = p.id || "";
    $("approval-plan-hash").textContent = p.plan_hash || "";
    $("approval-move-count").textContent = String(counts.MOVE || 0);
    $("approval-kept-count").textContent = String(counts.PROTECT || 0);
    $("approval-risk-summary").textContent = `LOW: ${risks.LOW}, MEDIUM: ${risks.MEDIUM}, HIGH: ${risks.HIGH}`;
    const dialog = $("approval-dialog");
    if (dialog && !dialog.open) dialog.showModal();
    if (motionOk()) {
      const card = document.querySelector("#approval-dialog .modal-card");
      if (card) {
        gsap.killTweensOf(card);
        gsap.fromTo(
          card,
          { autoAlpha: 0, y: 14, scale: 0.97 },
          {
            autoAlpha: 1,
            y: 0,
            scale: 1,
            duration: 0.26,
            ease: "power3.out",
            overwrite: "auto",
            clearProps: "opacity,visibility,transform",
          },
        );
      }
    }
  }

  function cancelOrganizerDialog() {
    const org = state.organizer;
    const dialog = $("approval-dialog");
    if (dialog && dialog.open) dialog.close();
    if (org.phase !== "awaiting-confirm") return;
    stopOrganizerPolling();
    org.busy = false;
    org.phase = "idle";
    setBusy("Ready");
    renderOrganizerResult("neutral", "Canceled — no files moved.", "The plan was not approved. Nothing was changed.", null);
    renderOrganizerHome(org.overviewData, org.plan);
  }

  async function organizeFiles() {
    const org = state.organizer;
    if (org.busy) return;
    if (state.recoveryActive) {
      switchSection("history");
      return;
    }
    if (!org.hasConfig) {
      toggleFileRouter(true);
      return;
    }
    org.result = null;
    const activityEl = $("org-activity");
    if (activityEl) activityEl.classList.remove("hidden");
    const resultEl = $("org-result");
    if (resultEl) resultEl.classList.add("hidden");
    const liveStage = $("live-move-stage");
    if (liveStage) liveStage.classList.add("hidden");
    const movingPanel = $("moving-panel");
    if (movingPanel) movingPanel.classList.add("hidden");
    const scanStage = $("scan-stage");
    if (scanStage) scanStage.classList.remove("hidden");
    const execStage = $("exec-stage");
    if (execStage) execStage.classList.add("hidden");
    org.movingRows = [];
    org.busy = true;
    org.phase = "preparing";
    org.plan = null;
    org.txId = null;
    org.baselineTxIds = new Set();
    org.pollError = null;
    setBusy("Scanning files...");
    startPixelStage("scan");
    renderOrganizerHome(org.overviewData, null);
    try {
      const useAi = $("chk-use-ai") ? $("chk-use-ai").checked : false;
      const model = $("set-ai-model") && $("set-ai-model").value ? $("set-ai-model").value : null;
      const res = await invoke("cmd_run_analysis", { useAi, model });
      const planId = res && res.plan && res.plan.plan_id;
      if (!planId) throw new Error("Analysis finished without a plan id");
      const plan = await fetchPlanDetail(planId);
      stopPixelStage("scan", "complete");
      org.plan = plan;
      const counts = (plan.summary && plan.summary.counts) || {};
      const moveCount = Number(counts.MOVE || 0);
      if (moveCount === 0) {
        org.busy = false;
        org.phase = "idle";
        setBusy("Ready");
        renderOrganizerResult("success", "Nothing needs to move", "Everything is safe or kept untouched.", null);
        renderOrganizerHome(org.overviewData, plan);
        await loadOverview();
        return;
      }
      org.phase = "awaiting-confirm";
      setBusy("Review and confirm...");
      openApprovalDialog(plan);
      renderOrganizerHome(org.overviewData, plan);
    } catch (e) {
      stopPixelStage("scan", "error");
      org.busy = false;
      org.phase = "idle";
      setBusy("Ready");
      renderOrganizerResult("error", "Could not start — no files moved", String(e), null);
      renderOrganizerHome(org.overviewData, org.plan);
      await loadOverview();
    }
  }

  async function confirmOrganizerDialog() {
    const org = state.organizer;
    if (!org.busy || org.phase !== "awaiting-confirm" || !org.plan) return;
    const plan = org.plan;
    const dialog = $("approval-dialog");
    if (dialog && dialog.open) dialog.close();
    const confirmBtn = $("btn-confirm-approve");
    if (confirmBtn) confirmBtn.disabled = true;
    org.phase = "approving";
    setBusy("Approving plan...");
    renderOrganizerHome(org.overviewData, plan);
    try {
      await invoke("cmd_approve_plan", { planId: plan.id });
    } catch (e) {
      org.busy = false;
      org.phase = "idle";
      setBusy("Ready");
      renderOrganizerResult("error", "Not started — no files moved", String(e), null);
      renderOrganizerHome(org.overviewData, plan);
      await loadOverview();
      if (confirmBtn) confirmBtn.disabled = false;
      return;
    }
    org.phase = "moving";
    setBusy("Moving files...");
    const scanStage = $("scan-stage");
    if (scanStage) scanStage.classList.add("hidden");
    const execStage = $("exec-stage");
    if (execStage) execStage.classList.add("hidden");
    startPixelStage("exec");
    renderMovingRows((plan.items || []).filter((item) => item.action === "MOVE"));
    renderOrganizerHome(org.overviewData, plan);
    const baseline = new Set();
    try {
      const txs = await invoke("cmd_history");
      for (const tx of txs || []) {
        if (tx.plan_id === plan.id) baseline.add(tx.id);
      }
    } catch (_) {
      // Empty baseline is safe: any tx for this fresh plan is new.
    }
    org.baselineTxIds = baseline;
    org.txId = null;
    org.pollError = null;
    let res = null;
    let applyErr = null;
    pollOrganizerProgress(plan, baseline);
    try {
      res = await invoke("cmd_apply_plan", { planId: plan.id, execute: true, allowHighRisk: false });
    } catch (e) {
      applyErr = e;
    } finally {
      stopOrganizerPolling();
    }
    if (res && res.state === "COMMITTED") {
      let gotProgress = false;
      if (res.tx_id) {
        try {
          const finalProgress = await invoke("cmd_tx_progress", { txId: res.tx_id });
          if (
            finalProgress &&
            Array.isArray(finalProgress.operations) &&
            finalProgress.operations.length > 0
          ) {
            updateMovingRows(finalProgress.operations);
            gotProgress = true;
          }
        } catch (_) {
          // Fall back to the authoritative apply response below.
        }
      }
      if (!gotProgress) markMovingRowsMoved();
      stopPixelStage("exec", "complete");
      stopLivePipeAnimation();
      org.busy = false;
      org.phase = "idle";
      setBusy("Ready");
      const moved = Number(res.moved || 0);
      renderOrganizerResult(
        "success",
        moved > 0 ? `Moved ${moved} files` : "Nothing needed to move",
        moved > 0
          ? `Transaction ${res.tx_id || "tx"} finished and verified.`
          : "Everything was already safe or kept untouched.",
        moved > 0 ? "history" : null,
      );
      renderOrganizerHome(org.overviewData, plan);
      if (confirmBtn) confirmBtn.disabled = false;
      await loadOverview();
      return;
    }
    let tx = null;
    let discoveryFailed = false;
    try {
      const txs = await invoke("cmd_history");
      if (org.txId) {
        tx = (txs || []).find((t) => t.id === org.txId) || null;
      }
      if (!tx) {
        tx = (txs || []).find((t) => t.plan_id === plan.id && !baseline.has(t.id)) || null;
      }
    } catch (_) {
      discoveryFailed = true;
    }
    if (tx) {
      try {
        const progress = await invoke("cmd_tx_progress", { txId: tx.id });
        if (progress && Array.isArray(progress.operations)) {
          updateMovingRows(progress.operations);
        }
      } catch (_) {
        discoveryFailed = true;
      }
    }
    stopPixelStage("exec", "error");
    stopLivePipeAnimation();
    org.busy = false;
    org.phase = "idle";
    setBusy("Ready");
    if (discoveryFailed) {
      renderOrganizerResult(
        "warn",
        "Result unknown — check Execution History before retrying.",
        String(applyErr || "Could not confirm the transaction result."),
        "history",
      );
    } else if (tx) {
      renderOrganizerResult(
        "error",
        "Needs attention — check what happened",
        `${String(applyErr || "Apply did not finish")} (transaction ${tx.id}: ${tx.state})`,
        "history",
      );
    } else {
      renderOrganizerResult("error", "Could not start — no files moved", String(applyErr || "The plan could not start."), null);
    }
    renderOrganizerHome(org.overviewData, plan);
    if (confirmBtn) confirmBtn.disabled = false;
    await loadOverview();
  }

  // Event bindings
  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => switchSection(btn.dataset.section));
  });

  // Keyboard shortcuts Alt+1..7 and Escape to close File Router
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      const drawer = $("file-router-drawer");
      if (drawer && !drawer.classList.contains("hidden")) {
        toggleFileRouter(false);
        return;
      }
    }
    if (e.altKey && e.key >= "1" && e.key <= "7") {
      const sections = ["overview", "inventory", "projects", "graph", "plan", "history", "settings"];
      switchSection(sections[Number(e.key) - 1]);
    }
  });

  $("btn-go-recovery").addEventListener("click", () => switchSection("history"));
  $("btn-org-recovery").addEventListener("click", () => switchSection("history"));
  $("btn-refresh-all").addEventListener("click", () => {
    if (!state.organizer.busy) loadOverview();
  });
  $("btn-refresh-history").addEventListener("click", loadHistory);
  $("btn-organize").addEventListener("click", organizeFiles);
  const approvalDialog = $("approval-dialog");
  if (approvalDialog) {
    approvalDialog.addEventListener("cancel", (e) => {
      if (state.organizer.phase === "awaiting-confirm") {
        e.preventDefault();
        cancelOrganizerDialog();
      }
    });
  }
  $("btn-cancel-approve").addEventListener("click", cancelOrganizerDialog);
  $("btn-confirm-approve").addEventListener("click", confirmOrganizerDialog);

  $("btn-inv-search").addEventListener("click", () => {
    state.invOffset = 0;
    loadInventory();
  });
  $("inv-search").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      state.invOffset = 0;
      loadInventory();
    }
  });
  $("inv-status").addEventListener("change", () => {
    state.invOffset = 0;
    loadInventory();
  });
  $("inv-prev").addEventListener("click", () => {
    state.invOffset = Math.max(0, state.invOffset - state.invLimit);
    loadInventory();
  });
  $("inv-next").addEventListener("click", () => {
    state.invOffset += state.invLimit;
    loadInventory();
  });

  $("plan-select").addEventListener("change", (e) => loadPlanDetail(e.target.value));

  $("btn-save-settings").addEventListener("click", async () => {
    const roots = normalizeRootList(($("set-roots").value || "").split(/\r?\n/));
    const target = $("set-target").value.trim();
    try {
      await invoke("cmd_init_config", { roots, target });
      showToast("Configuration validated and saved.");
      await loadOverview();
    } catch (e) {
      showToast(String(e), true);
    }
  });

  $("btn-test-ai").addEventListener("click", async () => {
    try {
      setBusy(organizerBusyLabel() || "Testing local Ollama model...");
      const model = $("set-ai-model").value || null;
      const res = await invoke("cmd_models_test", { model });
      $("settings-output").textContent = JSON.stringify(res, null, 2);
      showToast(`Model ${res.model} responded cleanly.`);
    } catch (e) {
      $("settings-output").textContent = String(e);
      showToast(String(e), true);
    } finally {
      setIdleBusy();
    }
  });

  $("btn-run-doctor").addEventListener("click", async () => {
    try {
      const res = await invoke("cmd_doctor");
      $("settings-output").textContent = JSON.stringify(res, null, 2);
    } catch (e) {
      $("settings-output").textContent = String(e);
    }
  });

  let navRaf = 0;
  const scheduleNavPosition = () => {
    if (navRaf) return;
    navRaf = requestAnimationFrame(() => {
      navRaf = 0;
      positionNavIndicator(false);
    });
  };
  window.addEventListener("resize", scheduleNavPosition);
  if (typeof ResizeObserver !== "undefined") {
    const navList = document.querySelector(".nav-list");
    if (navList) new ResizeObserver(scheduleNavPosition).observe(navList);
  }

  const btnFileRouter = $("btn-file-router");
  if (btnFileRouter) btnFileRouter.addEventListener("click", () => toggleFileRouter());
  const btnCloseRouter = $("btn-close-router");
  if (btnCloseRouter) btnCloseRouter.addEventListener("click", () => toggleFileRouter(false));
  const btnRouterCancel = $("btn-router-cancel");
  if (btnRouterCancel) btnRouterCancel.addEventListener("click", () => toggleFileRouter(false));
  const btnScopeFolder = $("btn-scope-folder");
  if (btnScopeFolder) btnScopeFolder.addEventListener("click", () => applyRouterScopePreset("folder"));
  const btnScopeWindow = $("btn-scope-window");
  if (btnScopeWindow) btnScopeWindow.addEventListener("click", () => applyRouterScopePreset("window"));
  const btnRouterAddFolder = $("btn-router-add-folder");
  if (btnRouterAddFolder) {
    btnRouterAddFolder.addEventListener("click", () => pickAndAddFolder("router-roots", true));
  }
  const btnRouterPickTarget = $("btn-router-pick-target");
  if (btnRouterPickTarget) {
    btnRouterPickTarget.addEventListener("click", () => pickTargetFolder("router-target"));
  }
  const btnRouterClearTarget = $("btn-router-clear-target");
  if (btnRouterClearTarget) {
    btnRouterClearTarget.addEventListener("click", () => {
      if ($("router-target")) $("router-target").value = "";
      syncRouterTargetClearBtn();
    });
  }
  const btnHomeSelectFolder = $("btn-home-select-folder");
  if (btnHomeSelectFolder) {
    btnHomeSelectFolder.addEventListener("click", async () => {
      if (state.organizer.busy) return;
      try {
        const chosen = await invoke("cmd_pick_folder", { title: "Select folder to organize" });
        if (!chosen) return;
        const roots = normalizeRootList([chosen]);
        const customTarget = ($("router-target") && $("router-target").value.trim()) || "";
        const target = customTarget || deriveAutoTarget(roots);
        await invoke("cmd_init_config", { roots, target });
        const label = target.toLowerCase() === chosen.toLowerCase()
          ? `${pathBasename(chosen)} (in-place)`
          : `${pathBasename(chosen)} → ${pathBasename(target)}`;
        showToast(`Selected ${label}`);
        await loadOverview();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  }
  const routerRootsArea = $("router-roots");
  if (routerRootsArea) {
    routerRootsArea.addEventListener("input", renderRouterChips);
  }
  const btnSetAddFolder = $("btn-set-add-folder");
  if (btnSetAddFolder) {
    btnSetAddFolder.addEventListener("click", () => pickAndAddFolder("set-roots", false));
  }
  const btnSetPickTarget = $("btn-set-pick-target");
  if (btnSetPickTarget) {
    btnSetPickTarget.addEventListener("click", () => pickTargetFolder("set-target"));
  }
  const btnRouterClear = $("btn-router-clear");
  if (btnRouterClear) {
    btnRouterClear.addEventListener("click", async () => {
      try {
        await invoke("cmd_clear_config");
        if ($("router-roots")) $("router-roots").value = "";
        if ($("router-target")) $("router-target").value = "";
        renderRouterChips();
        showToast("File router cleared.");
        await loadOverview();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  }
  function deriveAutoTarget(roots) {
    if (!Array.isArray(roots) || roots.length === 0) return "";
    const first = String(roots[0] || "").replace(/[\\/]+$/, "");
    if (!first) return "";
    if (roots.length === 1) {
      return first;
    }
    const idx = Math.max(first.lastIndexOf("\\"), first.lastIndexOf("/"));
    if (idx > 2) {
      return `${first.slice(0, idx)}\\Organized`;
    }
    return first;
  }

  const btnRouterSave = $("btn-router-save");
  if (btnRouterSave) {
    btnRouterSave.addEventListener("click", async () => {
      const roots = normalizeRootList(($("router-roots").value || "").split(/\r?\n/));
      const customTarget = ($("router-target").value || "").trim();
      const target = customTarget || deriveAutoTarget(roots);
      try {
        await invoke("cmd_init_config", { roots, target });
        toggleFileRouter(false);
        showToast(`File router saved → ${pathBasename(target)}`);
        await loadOverview();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  }

  const btnToggleInspect = $("btn-toggle-inspect");
  const navDrawer = $("tui-nav-drawer");
  if (btnToggleInspect && navDrawer) {
    btnToggleInspect.addEventListener("click", () => {
      const collapsed = navDrawer.classList.toggle("is-collapsed");
      btnToggleInspect.setAttribute("aria-expanded", String(!collapsed));
      btnToggleInspect.textContent = collapsed ? "[ inspect ]" : "[ hide ]";
      if (!collapsed) positionNavIndicator(false);
    });
  }

  const btnToggleMoveLog = $("btn-toggle-move-log");
  if (btnToggleMoveLog) {
    btnToggleMoveLog.addEventListener("click", () => {
      const panel = $("moving-panel");
      if (!panel) return;
      const hidden = panel.classList.toggle("hidden");
      btnToggleMoveLog.textContent = hidden ? "[ log ]" : "[ hide log ]";
    });
  }

  const winDragRegion = $("win-drag-region");
  if (winDragRegion) {
    winDragRegion.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      if (e.target && e.target.closest("button, input, textarea, select, a")) return;
      invoke("cmd_win_start_drag").catch(() => {});
    });
    winDragRegion.addEventListener("dblclick", (e) => {
      if (e.target && e.target.closest("button, input, textarea, select, a")) return;
      invoke("cmd_win_toggle_maximize").catch(() => {});
    });
  }
  const btnWinMin = $("btn-win-min");
  if (btnWinMin) btnWinMin.addEventListener("click", () => invoke("cmd_win_minimize").catch(() => {}));
  const btnWinMax = $("btn-win-max");
  if (btnWinMax) btnWinMax.addEventListener("click", () => invoke("cmd_win_toggle_maximize").catch(() => {}));
  const btnWinClose = $("btn-win-close");
  if (btnWinClose) btnWinClose.addEventListener("click", () => invoke("cmd_win_close").catch(() => {}));

  const btnTopHome = $("btn-top-home");
  if (btnTopHome) btnTopHome.addEventListener("click", () => switchSection("overview"));
  const btnTopSettings = $("btn-top-settings");
  if (btnTopSettings) {
    btnTopSettings.addEventListener("click", () => {
      const settingsPanel = $("section-settings");
      const isSettingsActive = settingsPanel && settingsPanel.classList.contains("active");
      switchSection(isSettingsActive ? "overview" : "settings");
    });
  }

  const themeSelect = $("set-theme-mode");
  if (themeSelect) {
    themeSelect.addEventListener("change", (e) => {
      const val = e.target.value === "light" ? "light" : "dark";
      document.documentElement.dataset.theme = val;
      try { localStorage.setItem("ifm.theme", val); } catch (_) { /* ignore */ }
    });
  }
  const accentSelect = $("set-accent-mode");
  if (accentSelect) {
    accentSelect.addEventListener("change", (e) => {
      const val = e.target.value || "lime";
      document.documentElement.dataset.accent = val;
      try { localStorage.setItem("ifm.accent", val); } catch (_) { /* ignore */ }
    });
  }
  const motionCheckbox = $("chk-ui-motion");
  if (motionCheckbox) {
    motionCheckbox.addEventListener("change", (e) => {
      uiMotionEnabled = !!e.target.checked;
      try { localStorage.setItem("ifm.motion", String(uiMotionEnabled)); } catch (_) { /* ignore */ }
      if (!uiMotionEnabled) stopLivePipeAnimation();
    });
  }

  applyUiPreferences();
  initPixelStages();
  enhanceAsciiArt();
  animateAsciiArt();
  startAsciiLoop();
  positionNavIndicator(false);
  loadOverview();
})();
