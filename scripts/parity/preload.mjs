const base = "https://api.appstoreconnect.apple.com/v1";
const target = process.env.TESTFLIGHT_MCP_BASE_URL;
const original = globalThis.fetch;

globalThis.fetch = (input, init) => {
  const url = typeof input === "string" ? input : (input.url ?? String(input));
  if (target && url.startsWith(base)) return original(target + url.slice(base.length), init);
  return original(input, init);
};
