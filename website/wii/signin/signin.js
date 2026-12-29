/* /wii/signin/ (docs/wii.md, "Signing in"): the player types the 6 digits their Wii shows, or its QR code brings them
   after the #, and presses Sign in. The Wii then gets their profile from accounts by itself. Nothing is sent before
   the button: a link with somebody else's code must not sign that Wii in by being opened. */
(function () {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const digits = (text) => text.replace(/\D/g, "").slice(0, 6);
  const spaced = (code) => (code.length > 3 ? `${code.slice(0, 3)} ${code.slice(3)}` : code);
  const here = () => `/wii/signin/${digits($("code").value) ? `#${digits($("code").value)}` : ""}`;

  function setError(text) {
    $("error").textContent = text || "";
    $("error").hidden = !text;
  }

  $("code").value = spaced(digits(location.hash));

  // The space follows the digits, but only while typing at the end, so the cursor stays put elsewhere.
  $("code").addEventListener("input", () => {
    const el = $("code");
    setError("");
    if (el.selectionStart === el.value.length) el.value = spaced(digits(el.value));
  });

  $("form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const code = digits($("code").value);
    if (code.length !== 6) {
      setError("Enter the 6 digits your Wii shows.");
      $("code").focus();
      return;
    }
    setError("");
    $("submit").disabled = true;
    try {
      await BrawlAuth.api("/v1/auth/wii/approve", { method: "POST", json: { code } });
      const { user } = BrawlAuth.session();
      $("done-who").textContent = `Your Wii will sign in as ${user.displayName}${user.connectCode ? ` (${user.connectCode})` : ""} in a few seconds.`;
      $("form").hidden = true;
      $("done").hidden = false;
      history.replaceState(null, "", "/wii/signin/");
    } catch (err) {
      if (err.status === 401) location.assign(BrawlAuth.loginUrl(here()));
      else setError(err.message);
    } finally {
      $("submit").disabled = false;
    }
  });

  BrawlAuth.requireLogin().then(() => {
    BrawlAuth.mountAccount($("account"), { afterLogout: () => location.assign(BrawlAuth.loginUrl(here())) });
    $("form").hidden = false;
    $(digits($("code").value).length === 6 ? "submit" : "code").focus();
  });
})();
