(() => {
  const hasGsap = typeof window.gsap !== "undefined";
  const reducedMotion = typeof window.matchMedia === "function"
    ? window.matchMedia("(prefers-reduced-motion: reduce)")
    : { matches: false };
  function motionOk() {
    return hasGsap && !reducedMotion.matches;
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
      if (ch === "#" || ch === "@") return 3;
      if (ch === "+" || ch === "*") return 2;
      if (":-=|/\\[]<>".includes(ch)) return 1;
      return 0;
    };
    const frag = document.createDocumentFragment();
    for (const ch of raw) {
      if (/\s/.test(ch)) {
        frag.appendChild(document.createTextNode(ch));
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
    gsap.fromTo(glyphs, { autoAlpha: 0 }, {
      autoAlpha: 1,
      duration: 0.32,
      ease: "power1.out",
      stagger: 0.002,
      overwrite: "auto",
      clearProps: "opacity,visibility",
      onInterrupt: () => gsap.set(glyphs, { autoAlpha: 1, clearProps: "opacity,visibility" }),
    });
  }

  function positionNavIndicator(animate) {
    const list = document.querySelector(".nav-list");
    const indicator = $("nav-indicator");
    if (!list || !indicator) return;
    const active = list.querySelector(".nav-btn.active");
    if (!active) return;
    list.classList.add("has-indicator");
    const y = active.offsetTop;
    const height = active.offsetHeight;
    if (hasGsap) {
      if (animate && motionOk()) {
        gsap.to(indicator, {
          y,
          height,
          duration: 0.28,
          ease: "power3.out",
          overwrite: "auto",
        });
      } else {
        gsap.killTweensOf(indicator);
        gsap.set(indicator, { y, height, overwrite: "auto" });
      }
    } else {
      indicator.style.top = `${y}px`;
      indicator.style.height = `${height}px`;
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

  const pendingLoads = new Set();
  let loadFailed = false;

  async function runLoader(label, work) {
    const token = { label };
    pendingLoads.add(token);
    if (pendingLoads.size === 1) loadFailed = false;
    setBusy(label);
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
        setBusy("Ready");
      } else {
        setBusy(Array.from(pendingLoads).pop().label);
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
    if (["PROTECTED", "PROJECT_MEMBER", "DEPENDENCY_TARGET", "BLOCKED", "ROLLBACK_REQUIRED", "PARTIAL_ROLLBACK", "FAILED", "AMBIGUOUS"].includes(s)) return "danger";
    if (["REVIEW", "MEDIUM", "HIGH", "DUPLICATE"].includes(s)) return "warn";
    if (["INDEPENDENT", "LOW", "COMMITTED", "VERIFIED", "APPROVED", "COMPLETED", "MOVE"].includes(s)) return "safe";
    return "info";
  }

  function switchSection(name) {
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
    if (name === "overview") loadOverview();
    if (name === "inventory") loadInventory();
    if (name === "projects") loadProjects();
    if (name === "graph") loadGraph();
    if (name === "plan") loadPlans();
    if (name === "history") loadHistory();
    if (name === "settings") loadSettings();
  }

  async function loadOverview() {
    return runLoader("Loading overview...", async () => {
      const data = await invoke("cmd_overview");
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
        $("btn-execute-apply").disabled = true;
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
        tdStatus.appendChild(badge(item.status, statusKind(item.status)));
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
        opt.textContent = `${p.id} (${p.status})`;
        sel.appendChild(opt);
      }
      if (plans && plans.length > 0) {
        await loadPlanDetail(plans[0].id);
      } else {
        state.currentPlan = null;
        $("plan-summary-bar").textContent = "No plans yet. Run analysis first.";
        const tbody = $("plan-items-tbody");
        tbody.innerHTML = "";
        appendEmptyRow(tbody, 6, "No items in this plan.");
      }
      await loadReviewQueue();
    });
  }

  async function loadPlanDetail(planId) {
    const plan = await invoke("cmd_load_plan", { planId });
    state.currentPlan = plan;
    const bar = $("plan-summary-bar");
    bar.innerHTML = "";
    bar.append(badge(plan.status, statusKind(plan.status)));
    const hashSpan = document.createElement("span");
    hashSpan.className = "mono";
    hashSpan.textContent = `Hash: ${plan.plan_hash}`;
    const counts = (plan.summary && plan.summary.counts) || {};
    const cntSpan = document.createElement("span");
    cntSpan.textContent = `MOVE: ${counts.MOVE || 0} • PROTECT: ${counts.PROTECT || 0} • REVIEW: ${counts.REVIEW || 0} • DUPLICATE: ${counts.DUPLICATE || 0}`;
    bar.append(cntSpan, hashSpan);

    $("btn-open-approve").disabled = plan.status !== "READY";
    $("btn-execute-apply").disabled = plan.status !== "APPROVED" || state.recoveryActive;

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
        tdState.appendChild(badge(tx.state, statusKind(tx.state)));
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
        tdState.appendChild(badge(op.state, statusKind(op.state)));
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
        invoke("cmd_overview"),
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

  // Event bindings
  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => switchSection(btn.dataset.section));
  });

  // Keyboard shortcuts Alt+1..7
  window.addEventListener("keydown", (e) => {
    if (e.altKey && e.key >= "1" && e.key <= "7") {
      const sections = ["overview", "inventory", "projects", "graph", "plan", "history", "settings"];
      switchSection(sections[Number(e.key) - 1]);
    }
  });

  $("btn-go-recovery").addEventListener("click", () => switchSection("history"));
  $("btn-refresh-all").addEventListener("click", loadOverview);
  $("btn-refresh-history").addEventListener("click", loadHistory);

  $("btn-run-analysis").addEventListener("click", async () => {
    const btn = $("btn-run-analysis");
    btn.disabled = true;
    startPixelStage("scan");
    let scanOutcome = "complete";
    try {
      setBusy("Running analysis...");
      const useAi = $("chk-use-ai").checked;
      const model = $("set-ai-model").value || null;
      const res = await invoke("cmd_run_analysis", { useAi, model });
      showToast(`Analysis complete. Plan ${res.plan.plan_id} ready.`);
      await loadOverview();
    } catch (e) {
      scanOutcome = "error";
      showToast(String(e), true);
    } finally {
      stopPixelStage("scan", scanOutcome);
      btn.disabled = false;
      setBusy("Ready");
    }
  });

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
  $("btn-rebuild-plan").addEventListener("click", async () => {
    try {
      const res = await invoke("cmd_rebuild_plan");
      showToast(`Built new plan ${res.plan_id}`);
      await loadPlans();
    } catch (e) {
      showToast(String(e), true);
    }
  });

  $("btn-open-approve").addEventListener("click", () => {
    if (!state.currentPlan) return;
    const p = state.currentPlan;
    const counts = (p.summary && p.summary.counts) || {};
    const risks = { LOW: 0, MEDIUM: 0, HIGH: 0, BLOCKED: 0 };
    for (const item of p.items || []) {
      if (item.action === "MOVE" && risks[item.risk] !== undefined) risks[item.risk]++;
    }
    $("approval-plan-id").textContent = p.id;
    $("approval-plan-hash").textContent = p.plan_hash;
    $("approval-move-count").textContent = String(counts.MOVE || 0);
    $("approval-risk-summary").textContent = `LOW: ${risks.LOW}, MEDIUM: ${risks.MEDIUM}, HIGH: ${risks.HIGH}`;
    $("approval-dialog").showModal();
    if (motionOk()) {
      const card = document.querySelector("#approval-dialog .modal-card");
      if (card) {
        gsap.killTweensOf(card);
        gsap.fromTo(card, { autoAlpha: 0, y: 14, scale: 0.97 }, {
          autoAlpha: 1,
          y: 0,
          scale: 1,
          duration: 0.26,
          ease: "power3.out",
          overwrite: "auto",
          clearProps: "opacity,visibility,transform",
        });
      }
    }
  });

  $("btn-cancel-approve").addEventListener("click", () => $("approval-dialog").close());
  $("btn-confirm-approve").addEventListener("click", async () => {
    if (!state.currentPlan) return;
    try {
      await invoke("cmd_approve_plan", { planId: state.currentPlan.id });
      $("approval-dialog").close();
      showToast(`Approved plan ${state.currentPlan.id}`);
      await loadPlans();
    } catch (e) {
      showToast(String(e), true);
    }
  });

  $("btn-preview-apply").addEventListener("click", async () => {
    if (!state.currentPlan) return;
    try {
      const res = await invoke("cmd_apply_plan", {
        planId: state.currentPlan.id,
        execute: false,
        allowHighRisk: false,
      });
      showToast(`Dry-run preview: ${(res.operations || []).length} move(s) planned. Zero files modified.`);
    } catch (e) {
      showToast(String(e), true);
    }
  });

  $("btn-execute-apply").addEventListener("click", async () => {
    if (!state.currentPlan) return;
    if (!confirm(`Execute approved plan ${state.currentPlan.id}? Files will be moved using the write-ahead journal.`)) return;
    const btn = $("btn-execute-apply");
    btn.disabled = true;
    startPixelStage("exec");
    let execOutcome = "complete";
    try {
      setBusy("Executing journaled moves...");
      const res = await invoke("cmd_apply_plan", {
        planId: state.currentPlan.id,
        execute: true,
        allowHighRisk: false,
      });
      showToast(`Executed plan: ${res.state} (tx ${res.tx_id || "none"})`);
      await loadPlans();
      await loadOverview();
    } catch (e) {
      execOutcome = "error";
      showToast(String(e), true);
    } finally {
      stopPixelStage("exec", execOutcome);
      if (state.currentPlan && state.currentPlan.status === "APPROVED" && !state.recoveryActive) {
        btn.disabled = false;
      }
      setBusy("Ready");
    }
  });

  $("btn-save-settings").addEventListener("click", async () => {
    const roots = $("set-roots").value.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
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
      setBusy("Testing local Ollama model...");
      const model = $("set-ai-model").value || null;
      const res = await invoke("cmd_models_test", { model });
      $("settings-output").textContent = JSON.stringify(res, null, 2);
      showToast(`Model ${res.model} responded cleanly.`);
    } catch (e) {
      $("settings-output").textContent = String(e);
      showToast(String(e), true);
    } finally {
      setBusy("Ready");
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

  initPixelStages();
  enhanceAsciiArt();
  animateAsciiArt();
  positionNavIndicator(false);
  loadOverview();
})();
