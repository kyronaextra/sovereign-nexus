(function () {
  "use strict";
  var path = location.pathname.replace(/\/index\.html$/, "/");
  if (path.length > 1 && path.endsWith("/")) path = path.slice(0, -1);
  document.querySelectorAll("a[data-nav]").forEach(function (link) {
    var target = link.getAttribute("data-nav");
    if (target === path) link.setAttribute("aria-current", "page");
  });

  document.addEventListener("click", function (event) {
    var button = event.target.closest("[data-copy]");
    if (!button) return;
    var value = button.getAttribute("data-copy") || "";
    var previous = button.textContent;
    function done(label) {
      button.textContent = label;
      setTimeout(function () { button.textContent = previous; }, 1400);
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(value).then(function () { done("Copied"); }, function () { done("Copy failed"); });
    } else {
      done("Copy failed");
    }
  });
})();
