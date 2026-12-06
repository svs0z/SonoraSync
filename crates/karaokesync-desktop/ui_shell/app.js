const I18N = {
  es: {
    sub: "SonoraSync Labs · Rust + Tauri v2",
    checking: "Comprobando...",
    startingTitle: "Iniciando SonoraSync Studio...",
    startingDesc: "Arrancando el motor IA local en segundo plano sin abrir navegador externo.",
    missingPill: "Motor IA requerido",
    missingTitle: "Activa el Motor IA local (una sola vez)",
    missingDesc: "El cascarón nativo pesa ~13 MB. Para sincronizar canciones con Demucs, Whisper y FFmpeg, descarga el motor oficial verificado con SHA-256 o selecciona un paquete .zip local.",
    readyPill: "Motor listo",
    readyTitle: "Motor IA verificado",
    readyDesc: "Puedes abrir Studio ahora o buscar actualizaciones.",
    btnDownload: "Descargar e instalar Motor IA",
    btnLocalZip: "Instalar desde .zip local",
    btnLaunch: "Abrir Studio",
    btnUpdates: "Buscar actualizaciones",
    offline: "Modo sin conexión (bloquear red)",
    keepZip: "Conservar .zip offline",
    componentsTitle: "Componentes de SonoraSync",
    clearCaches: "Limpiar caché",
    compInstalled: "Instalado",
    compSystem: "Sistema",
    compOptional: "Opcional",
    compInstall: "Instalar",
    compRemove: "Desinstalar",
    freeDisk: "{free} libres",
    integrity: "Verificación SHA-256 nativa",
    pickZipTitle: "Selecciona el paquete SonoraSync_Engine_*.zip",
    checkingUpdates: "Consultando versión más reciente...",
    upToDate: "Ya tienes la versión más reciente (v{v}).",
    updateFound: "Disponible v{latest} (actual v{current}).",
    btnInstallUpdate: "Actualizar app",
    btnReset: "Reiniciar datos",
    storageSummary: "Temp: {temp} · Modelos: {models} · Descargas: {downloads}",
    confirmRemoveComp: "¿Desinstalar el componente '{cid}'? Podrás volver a descargarlo cuando quieras.",
    unverifiedZipCancelled: "Instalación cancelada: el paquete .zip no pudo verificarse.",
    confirmReset: "¿Restablecer preferencias, caché local y librería?",
    confirmClearCaches: "¿Limpiar caché temporal? Pulsa Aceptar para limpiar solo temporales (para borrar también pesos de modelos Torch/HF usa Reinicio en Studio).",
  },
  en: {
    sub: "SonoraSync Labs · Rust + Tauri v2",
    checking: "Checking...",
    startingTitle: "Starting SonoraSync Studio...",
    startingDesc: "Launching the local AI engine cleanly in the background.",
    missingPill: "AI Engine required",
    missingTitle: "Activate the local AI Engine (one-time setup)",
    missingDesc: "The native shell is ~13 MB. Download the SHA-256 verified AI engine (Demucs, Whisper & FFmpeg) once, or install from a local .zip bundle.",
    readyPill: "Engine ready",
    readyTitle: "AI Engine verified",
    readyDesc: "You can launch Studio now or check for updates.",
    btnDownload: "Download & install AI Engine",
    btnLocalZip: "Install from local .zip",
    btnLaunch: "Launch Studio",
    btnUpdates: "Check updates",
    offline: "Offline mode (block network)",
    keepZip: "Keep offline .zip",
    componentsTitle: "SonoraSync Components",
    clearCaches: "Clear cache",
    compInstalled: "Installed",
    compSystem: "System",
    compOptional: "Optional",
    compInstall: "Install",
    compRemove: "Remove",
    freeDisk: "{free} free",
    integrity: "Native SHA-256 verification",
    pickZipTitle: "Select SonoraSync_Engine_*.zip bundle",
    checkingUpdates: "Checking latest release...",
    upToDate: "You are on the latest version (v{v}).",
    updateFound: "Update available: v{latest} (current v{current}).",
    btnInstallUpdate: "Update app",
    btnReset: "Reset data",
    storageSummary: "Temp: {temp} · Models: {models} · Downloads: {downloads}",
    confirmRemoveComp: "Remove component '{cid}'? You can download it again anytime.",
    unverifiedZipCancelled: "Installation cancelled: the .zip bundle could not be verified.",
    confirmReset: "Reset preferences, local cache and library?",
    confirmClearCaches: "Clear temporary cache? Click OK to clear temporary files only (to also delete Torch/HF model weights use Reset in Studio).",
  },
  pt: {
    sub: "SonoraSync Labs · Rust + Tauri v2",
    checking: "A verificar...",
    startingTitle: "A iniciar o SonoraSync Studio...",
    startingDesc: "A arrancar o motor de IA local em segundo plano.",
    missingPill: "Motor de IA necessário",
    missingTitle: "Ativa o Motor de IA local (apenas uma vez)",
    missingDesc: "A aplicação nativa pesa ~13 MB. Transfere o motor verificado com SHA-256 (Demucs, Whisper e FFmpeg) ou seleciona um pacote .zip local.",
    readyPill: "Motor pronto",
    readyTitle: "Motor de IA verificado",
    readyDesc: "Podes abrir o Studio agora ou procurar atualizações.",
    btnDownload: "Transferir e instalar Motor IA",
    btnLocalZip: "Instalar de .zip local",
    btnLaunch: "Abrir Studio",
    btnUpdates: "Procurar atualizações",
    offline: "Modo offline (bloquear rede)",
    keepZip: "Manter .zip offline",
    componentsTitle: "Componentes do SonoraSync",
    clearCaches: "Limpar cache",
    compInstalled: "Instalado",
    compSystem: "Sistema",
    compOptional: "Opcional",
    compInstall: "Instalar",
    compRemove: "Remover",
    freeDisk: "{free} livres",
    integrity: "Verificação SHA-256 nativa",
    pickZipTitle: "Seleciona o pacote SonoraSync_Engine_*.zip",
    checkingUpdates: "A consultar a versão mais recente...",
    upToDate: "Já tens a versão mais recente (v{v}).",
    updateFound: "Atualização disponível: v{latest} (atual v{current}).",
    btnInstallUpdate: "Atualizar app",
    btnReset: "Repor dados",
    storageSummary: "Temp: {temp} · Modelos: {models} · Transferências: {downloads}",
    confirmRemoveComp: "Remover o componente '{cid}'? Podes voltar a transferi-lo quando quiseres.",
    unverifiedZipCancelled: "Instalação cancelada: não foi possível verificar o pacote .zip.",
    confirmReset: "Repor preferências, cache local e biblioteca?",
    confirmClearCaches: "Limpar cache temporária? Clica em OK para limpar apenas temporários (para apagar também modelos Torch/HF usa Repor no Studio).",
  },
  fr: {
    sub: "SonoraSync Labs · Rust + Tauri v2",
    checking: "Vérification...",
    startingTitle: "Démarrage de SonoraSync Studio...",
    startingDesc: "Lancement du moteur IA local en arrière-plan.",
    missingPill: "Moteur IA requis",
    missingTitle: "Activer le moteur IA local (une seule fois)",
    missingDesc: "Le shell natif pèse ~13 Mo. Téléchargez le moteur vérifié par SHA-256 (Demucs, Whisper et FFmpeg) ou sélectionnez un fichier .zip local.",
    readyPill: "Moteur prêt",
    readyTitle: "Moteur IA vérifié",
    readyDesc: "Vous pouvez ouvrir Studio maintenant ou vérifier les mises à jour.",
    btnDownload: "Télécharger et installer le Moteur IA",
    btnLocalZip: "Installer depuis un .zip local",
    btnLaunch: "Ouvrir Studio",
    btnUpdates: "Vérifier les mises à jour",
    offline: "Mode hors ligne (bloquer réseau)",
    keepZip: "Garder le .zip hors ligne",
    componentsTitle: "Composants de SonoraSync",
    clearCaches: "Vider le cache",
    compInstalled: "Installé",
    compSystem: "Système",
    compOptional: "Optionnel",
    compInstall: "Installer",
    compRemove: "Supprimer",
    freeDisk: "{free} libres",
    integrity: "Vérification SHA-256 native",
    pickZipTitle: "Sélectionner SonoraSync_Engine_*.zip",
    checkingUpdates: "Vérification de la dernière version...",
    upToDate: "Vous utilisez déjà la dernière version (v{v}).",
    updateFound: "Mise à jour disponible : v{latest} (actuelle v{current}).",
    btnInstallUpdate: "Mettre à jour",
    btnReset: "Réinitialiser",
    storageSummary: "Temp : {temp} · Modèles : {models} · Téléchargements : {downloads}",
    confirmRemoveComp: "Supprimer le composant '{cid}' ? Vous pourrez le télécharger à nouveau.",
    unverifiedZipCancelled: "Installation annulée : le fichier .zip n'a pas pu être vérifié.",
    confirmReset: "Réinitialiser les préférences, le cache local et la bibliothèque ?",
    confirmClearCaches: "Vider le cache temporaire ? Cliquez sur OK pour nettoyer uniquement les fichiers temporaires (utilisez Réinitialiser dans Studio pour les modèles Torch/HF).",
  },
};

let lang = (localStorage.getItem("karaokesync_lang") || "es").slice(0, 2);
if (!I18N[lang]) lang = "es";

function tr(key, vars = {}) {
  let s = (I18N[lang] && I18N[lang][key]) || I18N.es[key] || key;
  for (const [k, v] of Object.entries(vars)) {
    s = s.replace(`{${k}}`, String(v));
  }
  return s;
}

const $ = (id) => document.getElementById(id);

function applyI18nStatic() {
  document.documentElement.lang = lang;
  $("lbl-sub").textContent = tr("sub");
  $("btn-download").textContent = tr("btnDownload");
  $("btn-local-zip").textContent = tr("btnLocalZip");
  $("btn-launch").textContent = tr("btnLaunch");
  $("btn-updates").textContent = tr("btnUpdates");
  if ($("btn-install-update")) $("btn-install-update").textContent = tr("btnInstallUpdate");
  if ($("btn-reset")) $("btn-reset").textContent = tr("btnReset");
  $("lbl-offline").textContent = tr("offline");
  if ($("lbl-keep-zip")) $("lbl-keep-zip").textContent = tr("keepZip");
  if ($("lbl-components")) $("lbl-components").textContent = tr("componentsTitle");
  if ($("btn-clear-caches")) $("btn-clear-caches").textContent = tr("clearCaches");
  $("lbl-integrity").textContent = tr("integrity");
  document.querySelectorAll(".lang-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.lang === lang);
  });
}

function fmtBytes(bytes) {
  const b = Number(bytes || 0);
  if (b <= 0) return "0 MB";
  if (b >= 1024 * 1024 * 1024) return `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  return `${(b / (1024 * 1024)).toFixed(1)} MB`;
}

function escapeHtml(s) {
  return String(s || "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

async function renderComponentsPanel() {
  const listEl = $("components-list");
  if (!listEl) return;
  try {
    const sum = await tauriInvoke("get_components_status");
    if (!sum || !Array.isArray(sum.components)) return;
    if ($("comp-free-disk") && sum.free_disk_bytes != null) {
      $("comp-free-disk").textContent = tr("freeDisk", { free: fmtBytes(sum.free_disk_bytes) });
    }
    if ($("storage-summary-line")) {
      $("storage-summary-line").textContent = tr("storageSummary", {
        temp: fmtBytes(sum.temp_cache_bytes),
        models: fmtBytes(sum.model_caches_bytes),
        downloads: fmtBytes(sum.downloads_bytes),
      });
    }
    listEl.innerHTML = sum.components.map((c) => {
      const badgeCls = c.installed ? "ok" : (c.system_detected ? "sys" : "");
      const badgeTxt = c.installed ? tr("compInstalled") : (c.system_detected ? tr("compSystem") : tr("compOptional"));
      const sizeTxt = c.disk_bytes > 0 ? ` · ${fmtBytes(c.disk_bytes)}` : "";
      const verTxt = c.version ? ` v${escapeHtml(c.version)}` : "";
      let actionHtml = "";
      if (!c.required) {
        if (c.installed) {
          actionHtml = `<button class="btn small" type="button" data-comp-remove="${escapeHtml(c.id)}">${escapeHtml(tr("compRemove"))}</button>`;
        } else {
          actionHtml = `<button class="btn small primary" type="button" data-comp-install="${escapeHtml(c.id)}">${escapeHtml(tr("compInstall"))}</button>`;
        }
      }
      return `<div class="comp-row">
        <div class="comp-info">
          <div class="comp-name">
            <span>${escapeHtml(c.name)}</span>
            <span class="comp-tag ${badgeCls}">${escapeHtml(badgeTxt)}${verTxt}${sizeTxt}</span>
          </div>
          <div class="comp-desc">${escapeHtml(c.description)}</div>
        </div>
        ${actionHtml}
      </div>`;
    }).join("");

    listEl.querySelectorAll("[data-comp-install]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const cid = btn.getAttribute("data-comp-install");
        if (!cid) return;
        setError("");
        setBusy(true);
        showProgress(5, `${tr("compInstall")}: ${cid}...`);
        try {
          await tauriInvoke("install_component", { componentId: cid, manifestUrl: null });
          hideProgress();
          await refreshStatus(false);
        } catch (err) {
          hideProgress();
          setError(String(err));
        } finally {
          setBusy(false);
        }
      });
    });

    listEl.querySelectorAll("[data-comp-remove]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const cid = btn.getAttribute("data-comp-remove");
        if (!cid) return;
        if (!window.confirm(tr("confirmRemoveComp", { cid }))) return;
        setError("");
        setBusy(true);
        try {
          await tauriInvoke("remove_component", { componentId: cid });
          await refreshStatus(false);
        } catch (err) {
          setError(String(err));
        } finally {
          setBusy(false);
        }
      });
    });
  } catch (_) {}
}

function setError(msg) {
  const box = $("error-box");
  if (!msg) {
    box.classList.remove("visible");
    box.textContent = "";
    return;
  }
  box.textContent = msg;
  box.classList.add("visible");
  $("status-dot").className = "dot err";
}

function setBusy(busy) {
  ["btn-download", "btn-local-zip", "btn-launch", "btn-updates", "chk-offline"].forEach((id) => {
    const el = $(id);
    if (el) el.disabled = busy;
  });
}

function showProgress(pct, msg) {
  const wrap = $("progress-wrap");
  wrap.classList.add("visible");
  $("progress-bar").style.width = `${Math.max(0, Math.min(100, pct)).toFixed(1)}%`;
  $("progress-pct").textContent = `${Math.round(pct)} %`;
  if (msg) $("progress-msg").textContent = msg;
}

function hideProgress() {
  $("progress-wrap").classList.remove("visible");
}

function tauriInvoke(cmd, args = {}) {
  return window.__TAURI__.core.invoke(cmd, args);
}

async function launchStudio() {
  setError("");
  setBusy(true);
  $("status-dot").className = "dot";
  $("status-pill").textContent = tr("checking");
  $("main-title").textContent = tr("startingTitle");
  $("main-desc").textContent = tr("startingDesc");
  showProgress(65, tr("startingTitle"));
  try {
    const url = await tauriInvoke("start_studio_engine");
    showProgress(100, "OK");
    window.location.replace(url);
  } catch (err) {
    hideProgress();
    setBusy(false);
    $("actions-row").style.display = "flex";
    setError(String(err));
  }
}

async function refreshStatus(autoLaunch) {
  try {
    const st = await tauriInvoke("get_engine_status");
    $("version-pill").textContent = `v${st.app_version}`;
    $("chk-offline").checked = Boolean(st.offline_mode);
    if ($("chk-keep-zip")) $("chk-keep-zip").checked = Boolean(st.keep_offline_zip);
    $("btn-download").disabled = Boolean(st.offline_mode);
    $("engine-path").textContent = st.engine_path || st.engine_dir;

    if (st.engine_installed) {
      $("status-dot").className = "dot";
      $("status-pill").textContent = tr("readyPill");
      $("main-title").textContent = tr("readyTitle");
      $("main-desc").textContent = tr("readyDesc");
      $("btn-launch").style.display = "inline-flex";
      if (autoLaunch) {
        // Arranque rápido: abrir Studio YA. El panel de componentes recorre cientos
        // de archivos para sumar tamaños y solo hace falta si el usuario se queda
        // en esta pantalla, así que no se espera antes de lanzar.
        await launchStudio();
      } else {
        $("actions-row").style.display = "flex";
        await renderComponentsPanel();
      }
    } else {
      await renderComponentsPanel();
      $("status-dot").className = "dot warn";
      $("status-pill").textContent = tr("missingPill");
      $("main-title").textContent = tr("missingTitle");
      $("main-desc").textContent = tr("missingDesc");
      $("btn-launch").style.display = "none";
      $("actions-row").style.display = "flex";
    }
  } catch (err) {
    $("actions-row").style.display = "flex";
    setError(String(err));
  }
}

function applyShellTheme() {
  try {
    const raw = localStorage.getItem("karaokesync_theme");
    if (!raw) return;
    const cfg = JSON.parse(raw);
    if (!cfg) return;
    document.documentElement.setAttribute(
      "data-appearance",
      cfg.appearance === "light" ? "light" : "dark"
    );
    let prim = String(cfg.primary || "");
    let acc = String(cfg.accent || "");
    if (cfg.preset === "violet" || acc.toLowerCase() === "#06d6a0") {
      prim = "#a855f7";
      acc = "#e879f9";
    }
    if (/^#[0-9a-fA-F]{6}$/.test(prim)) {
      document.documentElement.style.setProperty("--accent", prim);
      document.documentElement.style.setProperty("--accent-hover", `color-mix(in srgb, ${prim} 86%, #000000)`);
      const r = parseInt(prim.slice(1, 3), 16) / 255;
      const g = parseInt(prim.slice(3, 5), 16) / 255;
      const b = parseInt(prim.slice(5, 7), 16) / 255;
      const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      document.documentElement.style.setProperty("--btn-ink", lum > 0.48 ? "#071018" : "#f8fbff");
    }
    if (/^#[0-9a-fA-F]{6}$/.test(acc)) {
      document.documentElement.style.setProperty("--accent-secondary", acc);
    }
  } catch (_) {}
}

document.addEventListener("DOMContentLoaded", async () => {
  applyShellTheme();
  applyI18nStatic();

  document.querySelectorAll(".lang-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      lang = btn.dataset.lang;
      localStorage.setItem("karaokesync_lang", lang);
      applyI18nStatic();
      refreshStatus(false);
    });
  });

  if (window.__TAURI__ && window.__TAURI__.event) {
    window.__TAURI__.event.listen("engine-progress", (ev) => {
      const p = ev.payload || {};
      showProgress(Number(p.percent || 0), p.message || "");
    });
  }

  $("btn-launch").addEventListener("click", () => launchStudio());

  $("btn-local-zip").addEventListener("click", async () => {
    setError("");
    try {
      const selected = await window.__TAURI__.dialog.open({
        title: tr("pickZipTitle"),
        multiple: false,
        filters: [{ name: "SonoraSync Engine ZIP", extensions: ["zip"] }],
      });
      if (!selected) return;
      const zipPath = Array.isArray(selected) ? selected[0] : selected;
      setBusy(true);
      showProgress(5, "ZIP...");
      try {
        await tauriInvoke("install_engine_zip", {
          zipPath,
          expectedSha256: null,
          allowUnverified: false,
        });
      } catch (innerErr) {
        const msg = String(innerErr);
        const prefix = "UNVERIFIED_LOCAL_ZIP:";
        if (msg.startsWith(prefix)) {
          const rest = msg.slice(prefix.length);
          const sep = rest.indexOf("|");
          const humanMsg = sep >= 0 ? rest.slice(sep + 1) : rest;
          if (!window.confirm(humanMsg)) {
            throw new Error(tr("unverifiedZipCancelled"));
          }
          await tauriInvoke("install_engine_zip", {
            zipPath,
            expectedSha256: null,
            allowUnverified: true,
          });
        } else {
          throw innerErr;
        }
      }
      await launchStudio();
    } catch (err) {
      hideProgress();
      setBusy(false);
      setError(String(err));
    }
  });

  $("btn-download").addEventListener("click", async () => {
    setError("");
    setBusy(true);
    showProgress(3, tr("checkingUpdates"));
    try {
      await tauriInvoke("download_and_install_engine", { manifestUrl: null });
      await launchStudio();
    } catch (err) {
      hideProgress();
      setBusy(false);
      setError(String(err));
    }
  });

  $("btn-updates").addEventListener("click", async () => {
    setError("");
    setBusy(true);
    showProgress(40, tr("checkingUpdates"));
    try {
      const res = await tauriInvoke("check_for_updates", { manifestUrl: null });
      hideProgress();
      setBusy(false);
      $("main-desc").textContent = res.update_available
        ? tr("updateFound", { latest: res.latest_version, current: res.current_version })
        : tr("upToDate", { v: res.current_version });
      const btnUp = $("btn-install-update");
      if (btnUp) btnUp.style.display = res.update_available ? "" : "none";
    } catch (err) {
      hideProgress();
      setBusy(false);
      setError(String(err));
    }
  });

  if ($("btn-install-update")) {
    $("btn-install-update").addEventListener("click", async () => {
      setError("");
      setBusy(true);
      showProgress(5, tr("checkingUpdates"));
      try {
        await tauriInvoke("install_desktop_update", { manifestUrl: null });
      } catch (err) {
        hideProgress();
        setBusy(false);
        setError(String(err));
      }
    });
  }

  if ($("btn-reset")) {
    $("btn-reset").addEventListener("click", async () => {
      if (!window.confirm(tr("confirmReset"))) return;
      setError("");
      setBusy(true);
      try {
        await tauriInvoke("reset_app", { mode: "soft" });
        localStorage.removeItem("karaokesync_theme");
        await refreshStatus(false);
      } catch (err) {
        setError(String(err));
      } finally {
        setBusy(false);
      }
    });
  }

  $("chk-offline").addEventListener("change", async (e) => {
    setError("");
    try {
      const st = await tauriInvoke("set_offline_mode", { offline: e.target.checked });
      $("btn-download").disabled = Boolean(st.offline_mode);
    } catch (err) {
      setError(String(err));
    }
  });

  if ($("chk-keep-zip")) {
    $("chk-keep-zip").addEventListener("change", async (e) => {
      setError("");
      try {
        await tauriInvoke("set_keep_offline_zip", { keep: e.target.checked });
      } catch (err) {
        setError(String(err));
      }
    });
  }

  if ($("btn-clear-caches")) {
    $("btn-clear-caches").addEventListener("click", async () => {
      const incModels = window.confirm(tr("confirmClearCaches"));
      if (!incModels) return;
      setError("");
      setBusy(true);
      try {
        await tauriInvoke("clear_caches", { includeModels: false });
        await renderComponentsPanel();
      } catch (err) {
        setError(String(err));
      } finally {
        setBusy(false);
      }
    });
  }

  try {
    const saved = await tauriInvoke("get_saved_prefs");
    if (saved && saved.theme && typeof saved.theme === "object") {
      localStorage.setItem("karaokesync_theme", JSON.stringify(saved.theme));
      applyShellTheme();
    } else if (saved && typeof saved.theme === "string") {
      localStorage.setItem("karaokesync_theme", JSON.stringify({ preset: saved.theme }));
      applyShellTheme();
    }
    if (saved && saved.lang && ["es", "en", "pt", "fr"].includes(saved.lang)) {
      lang = saved.lang;
      localStorage.setItem("karaokesync_lang", lang);
      applyI18nStatic();
    }
  } catch (_) {}

  await refreshStatus(true);
});
