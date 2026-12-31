// CoreDir website: fills download links and release details from latest.json.
// The page works without JavaScript; these values are only an upgrade.
(function () {
  "use strict";

  function formatSize(bytes) {
    if (typeof bytes !== "number" || !isFinite(bytes) || bytes <= 0) {
      return "";
    }
    // Decimal megabytes, the same unit shown in the release notes and by Explorer.
    var mb = bytes / 1000000;
    if (mb >= 100) {
      return mb.toFixed(0) + " MB";
    }
    return mb.toFixed(2) + " MB";
  }

  function setText(name, value) {
    if (!value) {
      return;
    }
    var nodes = document.querySelectorAll('[data-update="' + name + '"]');
    for (var i = 0; i < nodes.length; i++) {
      nodes[i].textContent = value;
    }
  }

  function apply(data) {
    if (!data || typeof data !== "object") {
      return;
    }
    if (typeof data.url === "string" && /^https:\/\//.test(data.url)) {
      var links = document.querySelectorAll("a[data-download]");
      for (var i = 0; i < links.length; i++) {
        links[i].href = data.url;
      }
    }
    setText("version", data.version);
    setText("published", data.published);
    setText("notes", typeof data.notes === "string" && data.notes ? data.notes : "");
    var size = formatSize(data.size);
    if (size) {
      setText("size", size);
    }

    var sha = typeof data.sha256 === "string" ? data.sha256.trim().toLowerCase() : "";
    var shaNodes = document.querySelectorAll('[data-update="sha256"]');
    var copyBtn = document.querySelector("[data-copy-sha]");
    if (sha) {
      for (var j = 0; j < shaNodes.length; j++) {
        shaNodes[j].textContent = sha;
      }
      if (copyBtn) {
        copyBtn.hidden = false;
        copyBtn.addEventListener("click", function () {
          if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(sha).then(function () {
              copyBtn.textContent = "Copied";
              window.setTimeout(function () {
                copyBtn.textContent = "Copy";
              }, 1600);
            }).catch(function () {});
          }
        });
      }
    } else {
      for (var k = 0; k < shaNodes.length; k++) {
        shaNodes[k].textContent = "See the release page for the SHA-256 checksum.";
      }
      if (copyBtn) {
        copyBtn.hidden = true;
      }
    }
  }

  function load() {
    if (typeof fetch !== "function") {
      return;
    }
    fetch("./latest.json", { cache: "no-store" })
      .then(function (res) {
        if (!res.ok) {
          throw new Error("HTTP " + res.status);
        }
        return res.json();
      })
      .then(apply)
      .catch(function () {
        // Keep the static fallback text that is already in the HTML.
      });
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", load);
  } else {
    load();
  }
})();
