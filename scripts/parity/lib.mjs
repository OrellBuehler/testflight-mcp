export const call = (tool, args = {}, routes = [], opts = {}) => ({ tool, args, routes, ...opts });

const route =
  (method) =>
  (path, response = json({})) => ({
    method,
    path: path.startsWith("/v1/") ? path : `/v1${path}`,
    response,
  });

export const get = route("GET");
export const post = route("POST");
export const patch = route("PATCH");
export const del = route("DELETE");
export const put = route("PUT");
export const raw = (method, path, response) => ({ method, path, response });

export const json = (body, status = 200, headers = {}) => ({ status, body, headers });
export const text = (body, status = 200, headers = {}) => ({
  status,
  body: String(body),
  headers: { "content-type": "text/plain", ...headers },
});
export const bytes = (buffer, contentType = "application/octet-stream", status = 200) => ({
  status,
  body: Buffer.from(buffer),
  headers: { "content-type": contentType },
});
export const failure = (status, body = "") => text(body, status);
export const scenario = (name, env, cases) => ({ name, env, cases });
