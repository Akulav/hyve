// Hyve page helpers (the UI itself is rendered by the Rust server over the LiveView socket):
// drag & drop / file-picker uploads of mods and backups, and a "connection lost" hint.
(function () {
  "use strict";

  function zoneFor(el) {
    return el && el.closest ? el.closest("[data-dropzone]") : null;
  }

  function status(instance, text, cls, pct) {
    setStatus("drop-status-" + instance, text, cls, pct);
  }

  // `pct` (0-100) adds a small progress bar before the text
  function setStatus(id, text, cls, pct) {
    var s = document.getElementById(id);
    if (!s) return;
    s.className = "drop-status " + (cls || "");
    s.textContent = "";
    if (typeof pct === "number") {
      var bar = document.createElement("span");
      bar.className = "mini-progress";
      var fill = document.createElement("i");
      fill.style.width = Math.max(0, Math.min(100, pct)).toFixed(1) + "%";
      bar.appendChild(fill);
      s.appendChild(bar);
    }
    s.appendChild(document.createTextNode(text));
  }

  // POST with upload progress (fetch can't report it). Resolves with the parsed JSON reply.
  function post(url, body, onProgress) {
    return new Promise(function (resolve, reject) {
      var x = new XMLHttpRequest();
      x.open("POST", url);
      x.withCredentials = true;
      if (onProgress && x.upload) x.upload.onprogress = function (e) { if (e.lengthComputable) onProgress(e.loaded, e.total); };
      x.onload = function () {
        var j;
        try { j = JSON.parse(x.responseText); } catch (e) { j = { error: "HTTP " + x.status }; }
        j._ok = x.status >= 200 && x.status < 300;
        j._status = x.status;
        resolve(j);
      };
      x.onerror = function () { reject(new Error("connection lost")); };
      x.send(body);
    });
  }

  function upload(instance, files) {
    var list = Array.prototype.slice.call(files || []);
    if (!list.length) return;
    var form = new FormData();
    list.forEach(function (f) { form.append("file", f, f.name); });
    status(instance, "Uploading " + list.length + " file(s)…", "busy", 0);
    post("/api/instances/" + encodeURIComponent(instance) + "/mods", form, function (done, total) {
      var p = (done / total) * 100;
      status(instance, p >= 100 ? "Checking…" : "Uploading " + list.length + " file(s) · " + Math.floor(p) + "%", "busy", p);
    })
      .then(function (res) {
        if (!res.saved && !res.errors) res.errors = [res.error || "HTTP " + res._status];
        var ok = (res.saved || []).length, errs = res.errors || [];
        if (errs.length) status(instance, (ok ? ok + " added · " : "") + errs.join(" · "), "err");
        else status(instance, ok + " mod(s) added", "ok");
      })
      .catch(function (e) { status(instance, "Upload failed: " + e, "err"); });
  }

  // backup import: sent in 16 MiB pieces (a proxy like Cloudflare refuses single uploads over 100 MB)
  var CHUNK = 16 * 1024 * 1024;
  function uploadBackup(instance, files) {
    var f = files && files[0];
    if (!f) return;
    var sid = "backup-status-" + instance;
    if (!/\.zip$/i.test(f.name)) { setStatus(sid, "Choose a .zip file", "err"); return; }
    var up = "";
    while (up.length < 24) up += Math.random().toString(36).replace(/[^a-z0-9]/g, "");
    var base = "/api/instances/" + encodeURIComponent(instance) + "/backups/import?upload=" + up.slice(0, 24);
    var offset = 0;
    function reply(j) {
      if (!j._ok) throw new Error(j.error || "HTTP " + j._status);
      return j;
    }
    function next() {
      if (offset >= f.size) {
        setStatus(sid, "Uploaded " + f.name + " - importing (progress above)…", "busy", 100);
        return post(base + "&offset=" + offset + "&finish=1&name=" + encodeURIComponent(f.name), null)
          .then(reply)
          .then(function (j) { setStatus(sid, j.ok, "ok"); });
      }
      var end = Math.min(offset + CHUNK, f.size);
      var show = function (sent) {
        var p = ((offset + sent) / f.size) * 100;
        setStatus(sid, "Uploading " + f.name + " · " + Math.floor(p) + "%", "busy", p);
      };
      show(0);
      return post(base + "&offset=" + offset, f.slice(offset, end), function (done) { show(done); })
        .then(function (j) {
          // the server says where it is (a retried piece that had already landed): carry on from there
          if (j._status === 409 && typeof j.have === "number" && j.have >= 0 && j.have <= f.size) { offset = j.have; tries = 0; return next(); }
          if (j._status >= 500 && tries < 5) return retry();
          reply(j);
          offset = end; tries = 0;
          return next();
        }, function (e) {
          if (tries < 5) return retry();
          throw e;
        });
    }
    // a dropped connection or a busy server doesn't lose a big upload: the piece is sent again (5 times at most)
    var tries = 0;
    function retry() {
      tries++;
      setStatus(sid, "Connection trouble - trying again (" + tries + " of 5)…", "busy");
      return new Promise(function (r) { setTimeout(r, 1500 * tries); }).then(next);
    }
    next().catch(function (e) { setStatus(sid, "Import failed: " + (e.message || e), "err"); });
  }

  function send(kind, instance, files) {
    if (kind === "backup") uploadBackup(instance, files);
    else upload(instance, files);
  }

  var depth = 0;
  function hasFiles(e) {
    var t = e.dataTransfer && e.dataTransfer.types;
    return t && Array.prototype.indexOf.call(t, "Files") >= 0;
  }

  document.addEventListener("dragenter", function (e) {
    if (!hasFiles(e)) return;
    depth++;
    if (document.querySelector("[data-dropzone]")) document.body.classList.add("dragging");
  });
  document.addEventListener("dragleave", function () {
    depth = Math.max(0, depth - 1);
    if (!depth) document.body.classList.remove("dragging");
  });
  document.addEventListener("dragover", function (e) {
    if (!hasFiles(e)) return;
    e.preventDefault(); // allow dropping (and never let the browser open the file)
    var z = zoneFor(e.target);
    document.querySelectorAll("[data-dropzone].over").forEach(function (x) { if (x !== z) x.classList.remove("over"); });
    if (z) z.classList.add("over");
  });
  document.addEventListener("drop", function (e) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth = 0;
    document.body.classList.remove("dragging");
    document.querySelectorAll("[data-dropzone].over").forEach(function (x) { x.classList.remove("over"); });
    // dropped anywhere on a page that has a mod zone: upload to that instance
    var z = zoneFor(e.target) || document.querySelector("[data-dropzone]");
    if (z) send(z.getAttribute("data-dropzone"), z.getAttribute("data-instance"), e.dataTransfer.files);
  });
  // Dioxus's script cancels clicks on file inputs at the window and asks the desktop host for a native dialog,
  // which a browser (or this LiveView page) never answers: keep our upload inputs' clicks from reaching it, so the
  // browser's own file picker opens.
  document.addEventListener("click", function (e) {
    var t = e.target;
    if (t && t.matches && t.matches("input[type=file][data-upload]")) e.stopPropagation();
  });

  document.addEventListener("change", function (e) {
    var t = e.target;
    if (t && t.matches && t.matches("input[type=file][data-upload]")) {
      send(t.getAttribute("data-upload"), t.getAttribute("data-instance"), t.files);
      t.value = "";
    }
  }, true);

  // copy buttons (data-copy="text"): sign-in codes. navigator.clipboard needs a secure context
  // (127.0.0.1 is one; a LAN address over http is not), so fall back to a hidden textarea.
  document.addEventListener("click", function (e) {
    var b = e.target && e.target.closest ? e.target.closest("[data-copy]") : null;
    if (!b) return;
    var text = b.getAttribute("data-copy");
    function done() {
      var old = b.textContent;
      b.textContent = "Copied ✓";
      b.classList.add("copied");
      setTimeout(function () { b.textContent = old; b.classList.remove("copied"); }, 1500);
    }
    function fallback() {
      var t = document.createElement("textarea");
      t.value = text; t.style.position = "fixed"; t.style.opacity = "0";
      document.body.appendChild(t); t.select();
      try { document.execCommand("copy"); done(); } catch (_) {}
      document.body.removeChild(t);
    }
    if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(done, fallback);
    else fallback();
  });

  // sign out: a plain POST, then the server shows the sign-in page
  document.addEventListener("click", function (e) {
    var b = e.target && e.target.closest ? e.target.closest("[data-logout]") : null;
    if (!b) return;
    fetch("/logout", { method: "POST", credentials: "same-origin" }).finally(function () { location.replace("/"); });
  });

  // a closed connection after signing out (or a password change elsewhere): show the sign-in page
  var checking = false;
  function checkSignedIn() {
    if (checking) return;
    checking = true;
    setTimeout(function () {
      fetch("/api/status", { credentials: "same-origin", cache: "no-store" })
        .then(function (r) { if (r.status === 401) location.replace("/"); })
        .catch(function () {})
        .finally(function () { checking = false; });
    }, 800);
  }

  // connection hint: the LiveView client reconnects by itself
  var Native = window.WebSocket;
  if (Native) {
    window.WebSocket = function (url, proto) {
      var ws = proto ? new Native(url, proto) : new Native(url);
      ws.addEventListener("open", function () { document.body.classList.remove("offline"); });
      ws.addEventListener("close", function () { document.body.classList.add("offline"); checkSignedIn(); });
      return ws;
    };
    window.WebSocket.prototype = Native.prototype;
    ["CONNECTING", "OPEN", "CLOSING", "CLOSED"].forEach(function (k) { window.WebSocket[k] = Native[k]; });
  }
})();
