import { createServer } from "node:http";
import { createVerify } from "node:crypto";

function verifyAuthorization(header, publicKey) {
  if (!header) return null;
  const m = /^Bearer (.+)$/.exec(header);
  if (!m) return "malformed";
  const parts = m[1].split(".");
  if (parts.length !== 3) return "not a jwt";
  try {
    const head = JSON.parse(Buffer.from(parts[0], "base64url"));
    const body = JSON.parse(Buffer.from(parts[1], "base64url"));
    const verifier = createVerify("SHA256").update(`${parts[0]}.${parts[1]}`);
    const signed = verifier.verify(
      { key: publicKey, dsaEncoding: "ieee-p1363" },
      Buffer.from(parts[2], "base64url"),
    );
    const claims = body.exp - body.iat === 1200 && body.aud === "appstoreconnect-v1";
    return signed && claims && head.alg === "ES256" && head.typ === "JWT"
      ? `valid ES256 jwt kid=${head.kid} iss=${body.iss}`
      : `invalid jwt signed=${signed} claims=${claims} header=${JSON.stringify(head)}`;
  } catch (e) {
    return `unparseable jwt: ${e.message}`;
  }
}

function parseBody(body) {
  try {
    return JSON.parse(body);
  } catch {
    return body;
  }
}

function template(value, origin) {
  if (value === undefined || Buffer.isBuffer(value) || typeof value === "string") {
    return typeof value === "string" ? value.replaceAll("{{origin}}", origin) : value;
  }
  return JSON.parse(JSON.stringify(value).replaceAll("{{origin}}", origin));
}

export async function startMock(publicKey) {
  let routes = [];
  let used = new Map();
  let log = [];
  const server = createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", async () => {
      const url = new URL(req.url, "http://mock");
      const body = Buffer.concat(chunks).toString("utf8");
      log.push({
        method: req.method,
        path: url.pathname,
        query: url.search,
        accept: req.headers.accept ?? null,
        contentType: req.headers["content-type"] ?? null,
        authorization: verifyAuthorization(req.headers.authorization, publicKey),
        body: body === "" ? null : parseBody(body),
      });
      const candidates = routes.filter((r) => r.method === req.method && r.path === url.pathname);
      let route;
      if (candidates.length) {
        const key = `${req.method} ${url.pathname}`;
        const index = used.get(key) ?? 0;
        used.set(key, index + 1);
        route = candidates[Math.min(index, candidates.length - 1)];
      }
      const origin = `http://127.0.0.1:${server.address().port}`;
      const response = route?.response ?? {
        status: 599,
        body: `no fixture for ${req.method} ${url.pathname}`,
        headers: { "content-type": "text/plain" },
      };
      if (response.delay) await new Promise((r) => setTimeout(r, response.delay));
      const payload = template(response.body, origin);
      const isJson =
        payload !== undefined && !Buffer.isBuffer(payload) && typeof payload !== "string";
      res.writeHead(response.status ?? 200, {
        ...(isJson ? { "content-type": "application/vnd.api+json" } : {}),
        ...(response.headers ?? {}),
      });
      res.end(isJson ? JSON.stringify(payload) : (payload ?? ""));
    });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return {
    origin: `http://127.0.0.1:${server.address().port}`,
    reset(next = []) {
      routes = next;
      used = new Map();
      log = [];
    },
    take: () => log.splice(0),
    close: () => new Promise((r) => server.close(r)),
  };
}
