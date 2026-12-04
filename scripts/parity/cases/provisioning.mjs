import { X509Certificate } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { call, del, failure, get, json, patch, post, scenario, text } from "../lib.mjs";

const FIXTURE_CERT =
  "MIIB3TCCAYOgAwIBAgIUW5xKmwyuAsOOgDd6Nd5ww4OkO+MwCgYIKoZIzj0EAwIwRDEwMC4GA1UEAwwnVGVzdCBEaXN0cmlidXRpb246IEV4YW1wbGUgKFRFQU0wMDAwMDApMRAwDgYDVQQKDAdFeGFtcGxlMB4XDTI2MTEyMTE2MTUwN1oXDTM2MTExODE2MTUwN1owRDEwMC4GA1UEAwwnVGVzdCBEaXN0cmlidXRpb246IEV4YW1wbGUgKFRFQU0wMDAwMDApMRAwDgYDVQQKDAdFeGFtcGxlMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEOx4oyl+qnp5wfg17/MnDgYARkGcuX5oq3FJq/8D+PRW8MwSNknhBiOF9bCsIMU+uDdTOGwfLDuC0hSdcRo+zJ6NTMFEwHQYDVR0OBBYEFJ1p+72q6G0AWZYL1nBPtwMsVW5OMB8GA1UdIwQYMBaAFJ1p+72q6G0AWZYL1nBPtwMsVW5OMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIgRYk3nUCF7iuir10udaX0F6NTYJucwFwzRjALDZgnKgICIQDzM+bpg/EbXc7faRAi/vjsZ738duJ/QiqBCXCjmXDNnQ==";

const der = (tag, ...parts) => {
  const body = Buffer.concat(parts);
  const len =
    body.length < 0x80
      ? Buffer.from([body.length])
      : body.length < 0x100
        ? Buffer.from([0x81, body.length])
        : Buffer.from([0x82, body.length >> 8, body.length & 0xff]);
  return Buffer.concat([Buffer.from([tag]), len, body]);
};
const oid = (s) => {
  const n = s.split(".").map(Number);
  const out = [n[0] * 40 + n[1]];
  for (const v of n.slice(2)) {
    const bytes = [v & 0x7f];
    for (let r = v >> 7; r > 0; r >>= 7) bytes.unshift((r & 0x7f) | 0x80);
    out.push(...bytes);
  }
  return der(0x06, Buffer.from(out));
};
const attr = (o, tag, value) =>
  der(0x30, oid(o), der(tag, Buffer.isBuffer(value) ? value : Buffer.from(value)));
const rdn = (...attrs) => der(0x31, ...attrs);
const name = (...rdns) => der(0x30, ...rdns);
const utf8 = (v) => Buffer.from(v, "utf8");
const bmp = (v) => Buffer.from(v, "utf16le").swap16();
const CN = "2.5.4.3";
const O = "2.5.4.10";
const spki = new X509Certificate(Buffer.from(FIXTURE_CERT, "base64")).publicKey.export({
  type: "spki",
  format: "der",
});
const sigAlg = der(0x30, oid("1.2.840.10045.4.3.2"));

function cert({ serial = [0x01], subject, notAfter = ["17", "361118161507Z"], issuer } = {}) {
  const subj = subject ?? name(rdn(attr(CN, 0x0c, "Plain CN")));
  const tbs = der(
    0x30,
    der(0xa0, der(0x02, Buffer.from([2]))),
    der(0x02, Buffer.from(serial)),
    sigAlg,
    issuer ?? subj,
    der(
      0x30,
      der(0x17, Buffer.from("260101000000Z")),
      der(Number.parseInt(notAfter[0], 16), Buffer.from(notAfter[1])),
    ),
    subj,
    spki,
  );
  return der(0x30, tbs, sigAlg, der(0x03, Buffer.from([0, 1, 2, 3, 4, 5, 6, 7]))).toString(
    "base64",
  );
}

const certVariants = [
  cert({
    subject: name(rdn(attr(CN, 0x0c, 'Acme, Inc. + Co; <x> "q" \\ #h')), rdn(attr(O, 0x0c, "Org"))),
  }),
  cert({
    subject: name(
      rdn(attr(O, 0x0c, "Org"), attr(CN, 0x0c, "Multi")),
      rdn(attr(CN, 0x0c, "Second")),
    ),
  }),
  cert({ subject: name(rdn(attr(O, 0x0c, "No common name"))) }),
  cert({
    subject: name(rdn(attr(CN, 0x1e, bmp(""))), rdn(attr(O, 0x0c, "x"))),
    serial: [0x00, 0x8f, 0x01],
  }),
  cert({
    subject: name(
      rdn(attr(CN, 0x1e, bmp("Bmp ünï ✓"))),
      rdn(attr("1.2.840.113549.1.9.1", 0x16, "a@b.c")),
    ),
    notAfter: ["18", "20551231235959Z"],
  }),
  cert({
    subject: name(rdn(attr(CN, 0x0c, " lead and trail ")), rdn(attr("2.5.4.6", 0x13, "CH"))),
    serial: [0x00],
  }),
  cert({
    subject: name(rdn(attr(CN, 0x0c, "Ünïcødé ✓"))),
    serial: [0x12, 0x34],
    notAfter: ["17", "491231235959Z"],
  }),
  cert({
    subject: name(rdn(attr("1.2.3.4.5", 0x0c, "unknown oid")), rdn(attr(CN, 0x14, "T61 name"))),
  }),
  cert({ subject: name() }),
];

const xmlEscape = (s) => s.replaceAll("&", "&amp;");
const profileXml = ({
  devices,
  taskAllow = false,
  allDevices = false,
  icloud = true,
  certificates = [FIXTURE_CERT],
  extra = "",
  entitlements,
} = {}) => `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AppIDName</key>
	<string>${xmlEscape("Acme & Co App")}</string>
	<key>ApplicationIdentifierPrefix</key>
	<array>
		<string>TEAM000000</string>
	</array>
	<key>CreationDate</key>
	<date>2026-01-01T00:00:00Z</date>
	<key>Platform</key>
	<array>
		<string>iOS</string>
	</array>
	<key>DeveloperCertificates</key>
	<array>
${certificates.map((c) => `		<data>${c}</data>`).join("\n")}
	</array>
${
  entitlements ??
  `	<key>Entitlements</key>
	<dict>
		<key>application-identifier</key>
		<string>TEAM000000.com.acme.app</string>
		<key>aps-environment</key>
		<string>production</string>
${
  icloud
    ? `		<key>com.apple.developer.icloud-container-identifiers</key>
		<array>
			<string>iCloud.com.acme.app</string>
		</array>
`
    : ""
}		<key>get-task-allow</key>
		${taskAllow ? "<true/>" : "<false/>"}
		<key>keychain-access-groups</key>
		<array/>
	</dict>`
}
	<key>ExpirationDate</key>
	<date>2027-01-01T00:00:00Z</date>
	<key>Name</key>
	<string>Acme App Store</string>
${
  devices
    ? `	<key>ProvisionedDevices</key>
	<array>
${devices.map((d) => `		<string>${d}</string>`).join("\n")}
	</array>
`
    : ""
}${allDevices ? "	<key>ProvisionsAllDevices</key>\n	<true/>\n" : ""}${extra}	<key>TeamIdentifier</key>
	<array>
		<string>TEAM000000</string>
	</array>
	<key>TeamName</key>
	<string>Example Team</string>
	<key>UUID</key>
	<string>00000000-0000-0000-0000-000000000001</string>
</dict>
</plist>`;

const wrap = (xml) =>
  Buffer.concat([
    Buffer.from([0x30, 0x82, 0x0a, 0x00, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01]),
    Buffer.from(xml, "utf-8"),
    Buffer.from([0xa0, 0x82, 0x01, 0x00, 0x30, 0x82, 0x00, 0x10]),
  ]);
const profile = (options) => wrap(profileXml(options)).toString("base64");
const rawPlist = (body) =>
  wrap(`<?xml version="1.0"?><plist version="1.0">${body}</plist>`).toString("base64");

const profileResource = (content, extra = {}) => ({
  type: "profiles",
  id: "PR1",
  attributes: {
    name: "Acme App Store",
    profileType: "IOS_APP_STORE",
    profileState: "ACTIVE",
    uuid: "00000000-0000-0000-0000-000000000001",
    ...(content === undefined ? {} : { profileContent: content }),
    ...extra,
  },
  relationships: { bundleId: { data: { type: "bundleIds", id: "B1" } } },
});
const bundleIncluded = [
  {
    type: "bundleIds",
    id: "B1",
    attributes: { identifier: "com.acme.app", name: "Acme", platform: "IOS" },
  },
];
const getProfile = (content, extra) => [
  get("/profiles/PR1", json({ data: profileResource(content, extra), included: bundleIncluded })),
  get(
    "/profiles/PR1/devices",
    json({ data: [{ type: "devices", id: "D1", attributes: { name: "Phone", udid: "U1" } }] }),
  ),
  get(
    "/profiles/PR1/certificates",
    json({
      data: [
        { type: "certificates", id: "C1", attributes: { certificateType: "IOS_DISTRIBUTION" } },
      ],
    }),
  ),
];
const downloadProfile = (content) => [
  get("/profiles/PR1", json({ data: profileResource(content) })),
];

const device = (id, extra = {}) => ({
  type: "devices",
  id,
  attributes: {
    name: `Phone ${id}`,
    platform: "IOS",
    udid: `U-${id}`,
    status: "ENABLED",
    ...extra,
  },
});
const profileXmlBlocks = [
  profile({ devices: ["00000000-0000000000000001"], taskAllow: true }),
  profile(),
  profile({ devices: ["U1", "U2"] }),
  profile({ allDevices: true, icloud: false }),
  profile({ certificates: ["AAECAw==", ...certVariants] }),
  profile({ certificates: [] }),
];

const dataEntitlements = `	<key>Entitlements</key>
	<data>AAECAwQ=</data>`;
const odd = {
  entities: rawPlist(
    "<dict><key>Name</key><string>a &amp; b &lt;c&gt; &quot;d&quot; &apos;e&apos; &#65;&#x42;&#x1F600; &bogus; &#xZZ; &amp</string><key>n</key><integer>12abc</integer><key>r</key><real>1e3</real><key>r2</key><real>.5x</real><key>n2</key><integer>abc</integer><key>n3</key><integer> 007 </integer><key>big</key><integer>12345678901234567890</integer><key>neg</key><real>-0.0</real><key>inf</key><real>Infinity</real><key>dup</key><string>a</string><key>dup</key><string>b</string><key/><string>empty key</string><key>d</key><date>2026-01-01T00:00:00Z</date><key>dt</key><data>AAEC AwQ=</data><key>dt2</key><data/><key>Entitlements</key><dict><key>get-task-allow</key><true/><key>x</key><data>AAEC</data><key>y</key><dict><key>z</key><real>1.25</real></dict></dict><key>ProvisionedDevices</key><array><string>U1</string><integer>3</integer><data>AAA=</data></array></dict>",
  ),
  badCodePoint: rawPlist("<dict><key>Name</key><string>&#1114112;</string></dict>"),
  comment: rawPlist("<dict><!-- note --><key>Name</key><string>x</string></dict>"),
  notDict: rawPlist("<array><string>x</string></array>"),
  dataRoot: rawPlist("<data>AAEC</data>"),
  emptyRoot: wrap('<?xml version="1.0"?><plist version="1.0"/>').toString("base64"),
  badClose: rawPlist("<dict><key>Name</key><string>x</key></dict>"),
  unclosed: rawPlist("<dict><key>Name</key><string>x</string>"),
  unsupported: rawPlist("<dict><key>Name</key><integer/></dict>"),
  attrs: rawPlist(
    '<dict a="1"><key  x="y">Name</key><string  z="1">x</string><key>Dev</key><array/ ><key>E</key><true /></dict>',
  ),
  closeMismatch: rawPlist("<dict><key>Name</key><string>x</string></array>"),
  noKey: rawPlist("<dict><string>x</string></dict>"),
  dataEntitlements: wrap(profileXml({ entitlements: dataEntitlements })).toString("base64"),
  stringEntitlements: wrap(
    profileXml({ entitlements: "	<key>Entitlements</key>\n	<string>x</string>" }),
  ).toString("base64"),
  dataFields: rawPlist(
    "<dict><key>Name</key><data>AAEC</data><key>Platform</key><array><data>AQI=</data></array></dict>",
  ),
  noPlist: Buffer.from("not a profile").toString("base64"),
  noEnd: Buffer.from("<?xml version='1.0'?><plist>").toString("base64"),
  reversed: Buffer.from("</plist> then <?xml").toString("base64"),
};

const base = (extra = {}) => ({ profile_id: "PR1", ...extra });

const settings = [
  { key: "ICLOUD_VERSION", options: [{ key: "XCODE_6", enabled: true }, { key: "XCODE_5" }] },
  { key: "DATA_PROTECTION_PERMISSION_LEVEL" },
];
const dirty = [
  { options: [{ enabled: false, key: "XCODE_6", extra: 1 }], key: "ICLOUD_VERSION", other: "x" },
];

export default [
  call("list_devices", {}, [
    get("/devices", json({ data: [device("D1"), device("D2", { status: "DISABLED" })] })),
  ]),
  call("list_devices", { platform: "MAC_OS", status: "DISABLED", limit: 5 }, [
    get("/devices", json({ data: [] })),
  ]),
  call("list_devices", {}, [
    get(
      "/devices",
      json({ data: [device("D1")], links: { next: "{{origin}}/v1/devices?cursor=2" } }),
    ),
    get("/devices", json({ data: [device("D2")] })),
  ]),
  call("list_devices", {}, [get("/devices", json({ data: device("D9") }))]),
  call("list_devices", {}, [get("/devices", failure(403, "FORBIDDEN_ERROR"))]),
  call("list_devices", { platform: "TV_OS" }),
  call("list_devices", { limit: 201 }),

  call("list_certificates", {}, [
    get(
      "/certificates",
      json({
        data: [
          {
            type: "certificates",
            id: "C1",
            attributes: {
              certificateType: "IOS_DISTRIBUTION",
              activated: true,
              serialNumber: "AB",
            },
          },
        ],
      }),
    ),
  ]),
  call("list_certificates", { certificate_type: "MAC_INSTALLER_DISTRIBUTION", limit: 200 }, [
    get("/certificates", json({ data: [] })),
  ]),
  call("list_certificates", {}, [get("/certificates", failure(401, "NOT_AUTHORIZED"))]),
  call("list_certificates", { certificate_type: "NOPE" }),

  call("list_profiles", {}, [
    get(
      "/profiles",
      json({
        data: [
          profileResource(undefined, { createdDate: "2026-01-01T00:00:00Z" }),
          {
            type: "profiles",
            id: "PR2",
            attributes: { name: "No bundle" },
            relationships: { bundleId: { data: null } },
          },
          {
            type: "profiles",
            id: "PR3",
            attributes: { name: "Unresolved" },
            relationships: { bundleId: { data: { type: "bundleIds", id: "GONE" } } },
          },
          { type: "profiles", id: "PR4" },
        ],
        included: bundleIncluded,
      }),
    ),
  ]),
  call(
    "list_profiles",
    { profile_state: "INVALID", profile_type: "MAC_CATALYST_APP_DIRECT", limit: 1 },
    [get("/profiles", json({ data: [] }))],
  ),
  call("list_profiles", {}, [
    get(
      "/profiles",
      json({
        data: [profileResource(undefined)],
        included: bundleIncluded,
        links: { next: "{{origin}}/v1/profiles?cursor=2" },
      }),
    ),
    get("/profiles", json({ data: [{ ...profileResource(undefined), id: "PR9" }], included: [] })),
  ]),
  call("list_profiles", {}, [get("/profiles", failure(500, "boom"))]),
  call("list_profiles", { profile_type: "IOS_APP_STOR" }),

  call("list_bundle_ids", {}, [
    get(
      "/bundleIds",
      json({
        data: [
          {
            type: "bundleIds",
            id: "B1",
            attributes: { identifier: "com.acme.app", seedId: "TEAM" },
          },
        ],
      }),
    ),
  ]),
  call("list_bundle_ids", { identifier: "com.acme.app", platform: "UNIVERSAL", limit: 3 }, [
    get("/bundleIds", json({ data: [] })),
  ]),
  call("list_bundle_ids", { identifier: "" }, [get("/bundleIds", json({ data: [] }))]),
  call("list_bundle_ids", { identifier: 5 }),
  call("list_bundle_ids", {}, [get("/bundleIds", failure(404, "NOT_FOUND"))]),

  call("get_bundle_id", {}),
  call("get_bundle_id", { bundle_id_id: "", identifier: "" }),
  call("get_bundle_id", { bundle_id_id: "B 1/x" }, [
    get(
      "/bundleIds/B%201%2Fx",
      json({
        data: { type: "bundleIds", id: "B 1/x", attributes: { identifier: "com.acme.app" } },
      }),
    ),
    get(
      "/bundleIds/B%201%2Fx/bundleIdCapabilities",
      json({
        data: [
          {
            type: "bundleIdCapabilities",
            id: "B1_ICLOUD",
            attributes: { capabilityType: "ICLOUD", settings: [{ key: "ICLOUD_VERSION" }] },
          },
        ],
      }),
    ),
    get(
      "/bundleIds/B%201%2Fx/profiles",
      json({
        data: [{ type: "profiles", id: "PR1", attributes: { profileType: "IOS_APP_STORE" } }],
      }),
    ),
  ]),
  call("get_bundle_id", { bundle_id_id: "B1", identifier: "ignored" }, [
    get(
      "/bundleIds/B1",
      json({ data: { type: "bundleIds", id: "B1", attributes: { identifier: "com.acme.app" } } }),
    ),
    get("/bundleIds/B1/bundleIdCapabilities", json({ data: [] })),
    get("/bundleIds/B1/profiles", json({ data: [] })),
  ]),
  call("get_bundle_id", { identifier: "com.acme.app" }, [
    get(
      "/bundleIds",
      json({
        data: [
          { type: "bundleIds", id: "B2", attributes: { identifier: "com.acme.app.extension" } },
          { type: "bundleIds", id: "B1", attributes: { identifier: "com.acme.app" } },
        ],
      }),
    ),
    get(
      "/bundleIds/B1/bundleIdCapabilities",
      json({
        data: [
          {
            type: "bundleIdCapabilities",
            id: "B1_PUSH",
            attributes: { capabilityType: "PUSH_NOTIFICATIONS" },
          },
        ],
      }),
    ),
    get("/bundleIds/B1/profiles", json({ data: [] })),
  ]),
  call("get_bundle_id", { identifier: "com.acme.none" }, [get("/bundleIds", json({ data: [] }))]),
  call("get_bundle_id", { identifier: "com.acme.app" }, [get("/bundleIds", failure(429, "RATE"))]),
  call("get_bundle_id", { bundle_id_id: "B1" }, [
    get("/bundleIds/B1", json({ data: { type: "bundleIds", id: "B1", attributes: {} } })),
    get("/bundleIds/B1/bundleIdCapabilities", failure(403, "FORBIDDEN")),
    get("/bundleIds/B1/profiles", json({ data: [] })),
  ]),
  call("get_bundle_id", { bundle_id_id: "B1" }, [
    get("/bundleIds/B1", json({ data: null })),
    get("/bundleIds/undefined/bundleIdCapabilities", json({ data: [] })),
    get("/bundleIds/undefined/profiles", json({ data: [] })),
  ]),

  call("get_certificate", { certificate_id: "C1" }, [
    get(
      "/certificates/C1",
      json({ data: { type: "certificates", id: "C1", attributes: { name: "Dist" } } }),
    ),
  ]),
  call("get_certificate", { certificate_id: "C 1", include_content: true }, [
    get(
      "/certificates/C%201",
      json({
        data: { type: "certificates", id: "C 1", attributes: { certificateContent: "AAAA" } },
      }),
    ),
  ]),
  call("get_certificate", { certificate_id: "C1", include_content: false }, [
    get("/certificates/C1", json({ data: {} })),
  ]),
  call("get_certificate", { certificate_id: "C1" }, [get("/certificates/C1", json({}))]),
  call("get_certificate", { certificate_id: "C9" }, [
    get("/certificates/C9", failure(404, "NOT_FOUND")),
  ]),
  call("get_certificate", {}),

  ...profileXmlBlocks.map((content) => call("get_profile", base(), getProfile(content))),
  ...Object.entries(odd).map(([key, content]) =>
    call("get_profile", base(), getProfile(content), { label: key }),
  ),
  call("get_profile", base(), getProfile(undefined)),
  call("get_profile", base(), getProfile("")),
  call("get_profile", base(), getProfile(null)),
  call("get_profile", base(), getProfile(42)),
  call("get_profile", base(), getProfile({ a: 1 })),
  call("get_profile", base(), getProfile([profile(), "x"])),
  call("get_profile", base(), getProfile("!!!not base64???")),
  call("get_profile", base(), getProfile(profile().replace(/(.{60})/g, "$1\n"))),
  call(
    "get_profile",
    base(),
    getProfile(profile().replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "")),
  ),
  call("get_profile", base(), getProfile(profile().slice(0, 40))),
  call("get_profile", { profile_id: "PR 1" }, [
    get("/profiles/PR%201", json({ data: profileResource(profile()), included: bundleIncluded })),
    get("/profiles/PR%201/devices", json({ data: [] })),
    get("/profiles/PR%201/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", json({ data: { type: "profiles", id: "PR1" } })),
    get("/profiles/PR1/devices", json({ data: [] })),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", json({ data: null })),
    get("/profiles/PR1/devices", json({ data: [] })),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", json({})),
    get("/profiles/PR1/devices", json({ data: [] })),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", failure(404, "NOT_FOUND")),
    get("/profiles/PR1/devices", json({ data: [] })),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", json({ data: profileResource(profile()), included: bundleIncluded })),
    get("/profiles/PR1/devices", failure(500, "DEVICES")),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", base(), [
    get("/profiles/PR1", json({ data: profileResource(profile()), included: bundleIncluded })),
    get(
      "/profiles/PR1/devices",
      json({ data: [], links: { next: "{{origin}}/v1/profiles/PR1/devices?cursor=2" } }),
    ),
    get("/profiles/PR1/devices", json({ data: [device("D2")] })),
    get("/profiles/PR1/certificates", json({ data: [] })),
  ]),
  call("get_profile", {}),

  call("register_bundle_id", { identifier: "com.acme.app", name: "Acme", platform: "IOS" }, [
    post(
      "/bundleIds",
      json(
        { data: { type: "bundleIds", id: "B1", attributes: { identifier: "com.acme.app" } } },
        201,
      ),
    ),
  ]),
  call(
    "register_bundle_id",
    { identifier: "com.acme.*", name: "Wild", platform: "UNIVERSAL", seed_id: "TEAM1" },
    [post("/bundleIds", json({ data: { type: "bundleIds", id: "B2", attributes: {} } }, 201))],
  ),
  call("register_bundle_id", { identifier: "x", name: "", platform: "MAC_OS", seed_id: "" }, [
    post("/bundleIds", json({ data: { type: "bundleIds", id: "B3" } })),
  ]),
  call("register_bundle_id", { identifier: "com.acme.app", name: "Acme", platform: "IOS" }, [
    post("/bundleIds", failure(409, "ENTITY_ERROR")),
  ]),
  call("register_bundle_id", { identifier: "com.acme.app", name: "Acme" }),
  call("update_bundle_id", { bundle_id_id: "B 1", name: "New" }, [
    patch(
      "/bundleIds/B%201",
      json({ data: { type: "bundleIds", id: "B 1", attributes: { name: "New" } } }),
    ),
  ]),
  call("update_bundle_id", { bundle_id_id: "B1", name: "New" }, [
    patch("/bundleIds/B1", failure(404, "NOT_FOUND")),
  ]),
  call("delete_bundle_id", { bundle_id_id: "B 1" }, [del("/bundleIds/B%201", text("", 204))]),
  call("delete_bundle_id", { bundle_id_id: "B1" }, [del("/bundleIds/B1", failure(409, "IN_USE"))]),
  call("enable_capability", { bundle_id_id: "B1", capability_type: "ICLOUD", settings }, [
    post(
      "/bundleIdCapabilities",
      json(
        {
          data: {
            type: "bundleIdCapabilities",
            id: "B1_ICLOUD",
            attributes: { capabilityType: "ICLOUD" },
          },
        },
        201,
      ),
    ),
  ]),
  call("enable_capability", { bundle_id_id: "B1", capability_type: "PUSH_NOTIFICATIONS" }, [
    post(
      "/bundleIdCapabilities",
      json({ data: { type: "bundleIdCapabilities", id: "B1_PUSH", attributes: {} } }, 201),
    ),
  ]),
  call("enable_capability", { bundle_id_id: "B1", capability_type: "ICLOUD", settings: dirty }, [
    post(
      "/bundleIdCapabilities",
      json({ data: { type: "bundleIdCapabilities", id: "x", attributes: {} } }),
    ),
  ]),
  call("enable_capability", { bundle_id_id: "B1", capability_type: "ICLOUD", settings: [] }, [
    post(
      "/bundleIdCapabilities",
      json({ data: { type: "bundleIdCapabilities", id: "x", attributes: {} } }),
    ),
  ]),
  call(
    "enable_capability",
    {
      bundle_id_id: "B1",
      capability_type: "APPLE_ID_AUTH",
      settings: [
        {
          key: "APPLE_ID_AUTH_APP_CONSENT",
          options: [{ key: "PRIMARY_APP_CONSENT", enabled: true }],
        },
      ],
    },
    [post("/bundleIdCapabilities", failure(409, "ENTITY_ERROR.RELATIONSHIP.INVALID"))],
  ),
  call("enable_capability", {
    bundle_id_id: "B1",
    capability_type: "ICLOUD",
    settings: [{ key: "BAD" }],
  }),
  call("enable_capability", {
    bundle_id_id: "B1",
    capability_type: "ICLOUD",
    settings: [{ key: "ICLOUD_VERSION", options: [{ key: "XCODE_6", enabled: "yes" }] }],
  }),
  call("enable_capability", { bundle_id_id: "B1", capability_type: "NOPE" }),
  call(
    "update_capability",
    {
      capability_id: "B1_DATA_PROTECTION",
      settings: [
        {
          key: "DATA_PROTECTION_PERMISSION_LEVEL",
          options: [{ key: "COMPLETE_PROTECTION", enabled: true }],
        },
      ],
    },
    [
      patch(
        "/bundleIdCapabilities/B1_DATA_PROTECTION",
        json({ data: { type: "bundleIdCapabilities", id: "B1_DATA_PROTECTION", attributes: {} } }),
      ),
    ],
  ),
  call("update_capability", { capability_id: "B1/ICLOUD", settings: dirty }, [
    patch(
      "/bundleIdCapabilities/B1%2FICLOUD",
      json({ data: { type: "bundleIdCapabilities", id: "x", attributes: {} } }),
    ),
  ]),
  call("update_capability", { capability_id: "B1_ICLOUD", settings: [] }, [
    patch("/bundleIdCapabilities/B1_ICLOUD", failure(400, "BAD")),
  ]),
  call("update_capability", { capability_id: "B1_ICLOUD" }),
  call("disable_capability", { capability_id: "B1_ICLOUD" }, [
    del("/bundleIdCapabilities/B1_ICLOUD", text("", 204)),
  ]),
  call("disable_capability", { capability_id: "B1_ICLOUD" }, [
    del("/bundleIdCapabilities/B1_ICLOUD", failure(404, "NOT_FOUND")),
  ]),
  call(
    "create_certificate",
    {
      certificate_type: "IOS_DISTRIBUTION",
      csr_content:
        "  \n-----BEGIN CERTIFICATE REQUEST-----\nabc\n-----END CERTIFICATE REQUEST-----\n\t ",
    },
    [
      post(
        "/certificates",
        json(
          { data: { type: "certificates", id: "C1", attributes: { certificateContent: "AAAA" } } },
          201,
        ),
      ),
    ],
  ),
  call("create_certificate", { certificate_type: "DISTRIBUTION", csr_content: " ﻿x " }, [
    post("/certificates", failure(409, "LIMIT")),
  ]),
  call("create_certificate", { certificate_type: "DISTRIBUTION", csr_content: "" }, [
    post("/certificates", json({ data: null })),
  ]),
  call(
    "create_profile",
    {
      name: "Acme",
      profile_type: "IOS_APP_STORE",
      bundle_id_id: "B1",
      certificate_ids: ["C1", "C2"],
    },
    [post("/profiles", json({ data: profileResource("SECRET") }, 201))],
  ),
  call(
    "create_profile",
    {
      name: "Dev",
      profile_type: "IOS_APP_DEVELOPMENT",
      bundle_id_id: "B1",
      certificate_ids: ["C1"],
      device_ids: ["D1", "D2"],
    },
    [post("/profiles", json({ data: profileResource("SECRET") }, 201))],
  ),
  call(
    "create_profile",
    {
      name: "Adhoc",
      profile_type: "MAC_CATALYST_APP_ADHOC",
      bundle_id_id: "B1",
      certificate_ids: ["C1"],
      device_ids: ["D1"],
    },
    [post("/profiles", json({ data: profileResource(undefined) }))],
  ),
  call("create_profile", {
    name: "Dev",
    profile_type: "TVOS_APP_DEVELOPMENT",
    bundle_id_id: "B1",
    certificate_ids: ["C1"],
  }),
  call("create_profile", {
    name: "Adhoc",
    profile_type: "IOS_APP_ADHOC",
    bundle_id_id: "B1",
    certificate_ids: ["C1"],
    device_ids: [],
  }),
  call("create_profile", {
    name: "Store",
    profile_type: "MAC_APP_STORE",
    bundle_id_id: "B1",
    certificate_ids: ["C1"],
    device_ids: ["D1"],
  }),
  call(
    "create_profile",
    {
      name: "Store",
      profile_type: "IOS_APP_INHOUSE",
      bundle_id_id: "B1",
      certificate_ids: ["C1"],
      device_ids: [],
    },
    [post("/profiles", json({ data: { type: "profiles", id: "P" } }))],
  ),
  call(
    "create_profile",
    { name: "Store", profile_type: "IOS_APP_STORE", bundle_id_id: "B1", certificate_ids: ["C1"] },
    [post("/profiles", json({ data: null }))],
  ),
  call(
    "create_profile",
    { name: "Store", profile_type: "IOS_APP_STORE", bundle_id_id: "B1", certificate_ids: ["C1"] },
    [post("/profiles", json({}))],
  ),
  call(
    "create_profile",
    { name: "Store", profile_type: "IOS_APP_STORE", bundle_id_id: "B1", certificate_ids: ["C1"] },
    [post("/profiles", failure(409, "ENTITY_ERROR"))],
  ),
  call("create_profile", {
    name: "Store",
    profile_type: "IOS_APP_STORE",
    bundle_id_id: "B1",
    certificate_ids: [],
  }),
  call("create_profile", { name: "Store", profile_type: "IOS_APP_STORE", bundle_id_id: "B1" }),
  call("delete_profile", { profile_id: "PR 1" }, [del("/profiles/PR%201", text("", 204))]),
  call("delete_profile", { profile_id: "PR1" }, [del("/profiles/PR1", failure(404, "NOT_FOUND"))]),
  call("register_device", { name: "Phone", udid: "0000-TEST", platform: "IOS" }, [
    post("/devices", json({ data: device("D1") }, 201)),
  ]),
  call("register_device", { name: "Phone", udid: "0000-TEST", platform: "IOS" }, [
    post("/devices", failure(409, "DUP")),
  ]),
  call("register_device", { name: "Phone", udid: "0000-TEST", platform: "TV_OS" }),
  call("update_device", { device_id: "D 1", name: "New", status: "DISABLED" }, [
    patch("/devices/D%201", json({ data: device("D 1") })),
  ]),
  call("update_device", { device_id: "D1", status: "DISABLED" }, [
    patch("/devices/D1", json({ data: device("D1") })),
  ]),
  call("update_device", { device_id: "D1", name: "" }, [
    patch("/devices/D1", json({ data: device("D1") })),
  ]),
  call("update_device", { device_id: "D1" }),
  call("update_device", { device_id: "D1", name: "x" }, [
    patch("/devices/D1", failure(404, "NOT_FOUND")),
  ]),

  call("download_profile", base()),
  call("download_profile", base({ file_name: "", return_base64: false })),
  call("download_profile", base({ return_base64: true }), downloadProfile(profile())),
  call(
    "download_profile",
    base({ return_base64: true, file_name: "" }),
    downloadProfile(profile({ devices: ["U1"] })),
  ),
  call(
    "download_profile",
    base({ return_base64: true }),
    downloadProfile(profile().replace(/(.{60})/g, "$1\n")),
  ),
  call(
    "download_profile",
    base({ return_base64: true }),
    downloadProfile(profile().replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "")),
  ),
  call("download_profile", base({ file_name: "a.mobileprovision" }), downloadProfile(profile())),
  call(
    "download_profile",
    base({ file_name: "a.mobileprovision", return_base64: true }),
    downloadProfile(profile()),
  ),
  call("download_profile", base({ return_base64: true }), downloadProfile("")),
  call("download_profile", base({ return_base64: true }), downloadProfile(undefined)),
  call("download_profile", base({ return_base64: true }), downloadProfile(null)),
  call(
    "download_profile",
    base({ return_base64: true }),
    downloadProfile(Buffer.from([0x31, 1, 2]).toString("base64")),
  ),
  call(
    "download_profile",
    base({ return_base64: true }),
    downloadProfile(Buffer.from([0x30]).toString("base64")),
  ),
  call("download_profile", base({ return_base64: true }), downloadProfile(12)),
  call("download_profile", base({ return_base64: true }), downloadProfile(["MA=="])),
  call("download_profile", base({ return_base64: true }), [
    get("/profiles/PR1", json({ data: null })),
  ]),
  call("download_profile", base({ return_base64: true }), [get("/profiles/PR1", json({}))]),
  call("download_profile", base({ return_base64: true }), [
    get("/profiles/PR1", failure(404, "NOT_FOUND")),
  ]),
  call("download_profile", { profile_id: "PR 1", return_base64: true }, [
    get(
      "/profiles/PR%201",
      json({
        data: {
          ...profileResource(profile()),
          id: "PR 1",
          attributes: { name: "x", bytes: 1, profileContent: profile() },
        },
      }),
    ),
  ]),
  call("download_profile", {}),
];

const downloadRoot = mkdtempSync(join(tmpdir(), "parity-profiles-"));
const downloadDir = join(downloadRoot, "allowed");
const outside = join(downloadRoot, "outside");
mkdirSync(downloadDir);
mkdirSync(outside);
mkdirSync(join(downloadDir, "sub"));
mkdirSync(join(downloadDir, "isdir.mobileprovision"));
writeFileSync(join(downloadDir, "existing.mobileprovision"), "old");
writeFileSync(join(downloadDir, "plain.txt"), "x");
writeFileSync(join(outside, "victim.mobileprovision"), "keep");
symlinkSync(outside, join(downloadDir, "link"));
symlinkSync(join(outside, "victim.mobileprovision"), join(downloadDir, "symfile.mobileprovision"));
symlinkSync(join(downloadRoot, "missing"), join(downloadDir, "dangling.mobileprovision"));
symlinkSync(downloadDir, join(downloadRoot, "alias"));
process.on("exit", () => rmSync(downloadRoot, { recursive: true, force: true }));

const dl = (args, content = profile()) =>
  call("download_profile", base(args), downloadProfile(content));

export const scenarios = [
  scenario("download dir set", { ASC_DOWNLOAD_DIR: downloadDir }, [
    dl({ file_name: "new.mobileprovision", overwrite: true }),
    dl({ file_name: "new2.MobileProvision", overwrite: true, return_base64: true }),
    dl({ file_name: "sub/in-sub.mobileprovision", overwrite: true }),
    dl({ file_name: "./sub/../dot.mobileprovision", overwrite: true }),
    dl({ file_name: "sub//double.mobileprovision", overwrite: true }),
    dl({ file_name: "trailing.mobileprovision/", overwrite: true }),
    dl({ file_name: "existing.mobileprovision" }),
    dl({ file_name: "existing.mobileprovision", overwrite: false }),
    dl({ file_name: "existing.mobileprovision", overwrite: true }),
    dl({ file_name: "isdir.mobileprovision", overwrite: true }),
    dl({ file_name: "isdir.mobileprovision" }),
    dl({ file_name: "symfile.mobileprovision" }),
    dl({ file_name: "symfile.mobileprovision", overwrite: true }),
    dl({ file_name: "dangling.mobileprovision", overwrite: true }),
    dl({ file_name: "link/evil.mobileprovision", overwrite: true }),
    dl({ file_name: "../evil.mobileprovision", overwrite: true }),
    dl({ file_name: "sub/../../evil.mobileprovision", overwrite: true }),
    dl({ file_name: "../allowed/back.mobileprovision", overwrite: true }),
    dl({ file_name: "../../../../../../evil.mobileprovision", overwrite: true }),
    dl({ file_name: join(downloadDir, "abs.mobileprovision"), overwrite: true }),
    dl({ file_name: join(outside, "abs.mobileprovision"), overwrite: true }),
    dl({ file_name: "nosuch/x.mobileprovision", overwrite: true }),
    dl({ file_name: "plain.txt/x.mobileprovision" }),
    dl({ file_name: "acme.txt", overwrite: true }),
    dl({ file_name: "acme", overwrite: true }),
    dl({ file_name: ".mobileprovision", overwrite: true }),
    dl({ file_name: "..", overwrite: true }),
    dl({ file_name: "a.mobileprovision.", overwrite: true }),
    dl({ file_name: "a.b.mobileprovision", overwrite: true }),
    dl({ file_name: "nul\u0000.mobileprovision", overwrite: true }),
    dl({ file_name: "a.mobileprovision\u0000.txt", overwrite: true }),
    dl({ file_name: "unicode-ü.mobileprovision", overwrite: true }),
    dl({ file_name: "sub/in-sub.mobileprovision", overwrite: true }, ""),
    dl(
      { file_name: "sub/in-sub.mobileprovision", overwrite: true },
      Buffer.from([0x31]).toString("base64"),
    ),
    dl(
      { file_name: "new.mobileprovision", overwrite: true, return_base64: true },
      profile({ devices: ["U1"] }),
    ),
  ]),
  scenario("download dir via symlink", { ASC_DOWNLOAD_DIR: join(downloadRoot, "alias") }, [
    dl({ file_name: "viaalias.mobileprovision", overwrite: true }),
    dl({ file_name: "link/evil.mobileprovision", overwrite: true }),
  ]),
  scenario("download dir missing", { ASC_DOWNLOAD_DIR: join(downloadRoot, "nope") }, [
    dl({ file_name: "a.mobileprovision", overwrite: true }),
    dl({ file_name: "a.mobileprovision" }),
    dl({ return_base64: true }),
  ]),
  scenario("download dir is a file", { ASC_DOWNLOAD_DIR: join(downloadDir, "plain.txt") }, [
    dl({ file_name: "a.mobileprovision" }),
    dl({ return_base64: true }),
  ]),
  scenario("download dir empty", { ASC_DOWNLOAD_DIR: "" }, [
    dl({ file_name: "a.mobileprovision", overwrite: true }),
  ]),
];
