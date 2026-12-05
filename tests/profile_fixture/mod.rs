#![allow(dead_code)]

use base64::Engine;

const CERTIFICATE_DER: &str = "MIIB3TCCAYOgAwIBAgIUW5xKmwyuAsOOgDd6Nd5ww4OkO+MwCgYIKoZIzj0EAwIwRDEwMC4GA1UEAwwnVGVzdCBEaXN0cmlidXRpb246IEV4YW1wbGUgKFRFQU0wMDAwMDApMRAwDgYDVQQKDAdFeGFtcGxlMB4XDTI2MTEyMTE2MTUwN1oXDTM2MTExODE2MTUwN1owRDEwMC4GA1UEAwwnVGVzdCBEaXN0cmlidXRpb246IEV4YW1wbGUgKFRFQU0wMDAwMDApMRAwDgYDVQQKDAdFeGFtcGxlMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEOx4oyl+qnp5wfg17/MnDgYARkGcuX5oq3FJq/8D+PRW8MwSNknhBiOF9bCsIMU+uDdTOGwfLDuC0hSdcRo+zJ6NTMFEwHQYDVR0OBBYEFJ1p+72q6G0AWZYL1nBPtwMsVW5OMB8GA1UdIwQYMBaAFJ1p+72q6G0AWZYL1nBPtwMsVW5OMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIgRYk3nUCF7iuir10udaX0F6NTYJucwFwzRjALDZgnKgICIQDzM+bpg/EbXc7faRAi/vjsZ738duJ/QiqBCXCjmXDNnQ==";

pub const FIXTURE_CERTIFICATE_SERIAL: &str = "5B9C4A9B0CAE02C38E80377A35DE70C383A43BE3";

#[derive(Default)]
pub struct ProfileOptions {
    pub devices: Option<Vec<&'static str>>,
    pub task_allow: bool,
    pub all_devices: bool,
    pub no_icloud: bool,
    pub certificates: Option<Vec<&'static str>>,
}

pub fn profile_xml(options: &ProfileOptions) -> String {
    let certificates = options
        .certificates
        .clone()
        .unwrap_or_else(|| vec![CERTIFICATE_DER]);
    let certs: Vec<String> = certificates
        .iter()
        .map(|c| format!("\t\t<data>{c}</data>"))
        .collect();
    let icloud = if options.no_icloud {
        ""
    } else {
        "\t\t<key>com.apple.developer.icloud-container-identifiers</key>\n\t\t<array>\n\t\t\t<string>iCloud.com.acme.app</string>\n\t\t</array>\n\t\t<key>com.apple.developer.icloud-services</key>\n\t\t<array>\n\t\t\t<string>CloudKit</string>\n\t\t</array>\n"
    };
    let task_allow = if options.task_allow {
        "<true/>"
    } else {
        "<false/>"
    };
    let devices = match &options.devices {
        Some(devices) => {
            let items: Vec<String> = devices
                .iter()
                .map(|d| format!("\t\t<string>{d}</string>"))
                .collect();
            format!(
                "\t<key>ProvisionedDevices</key>\n\t<array>\n{}\n\t</array>\n",
                items.join("\n")
            )
        }
        None => String::new(),
    };
    let all_devices = if options.all_devices {
        "\t<key>ProvisionsAllDevices</key>\n\t<true/>\n"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>AppIDName</key>\n\t<string>Acme &amp; Co App</string>\n\t<key>ApplicationIdentifierPrefix</key>\n\t<array>\n\t\t<string>TEAM000000</string>\n\t</array>\n\t<key>CreationDate</key>\n\t<date>2026-01-01T00:00:00Z</date>\n\t<key>Platform</key>\n\t<array>\n\t\t<string>iOS</string>\n\t</array>\n\t<key>DeveloperCertificates</key>\n\t<array>\n{certs}\n\t</array>\n\t<key>Entitlements</key>\n\t<dict>\n\t\t<key>application-identifier</key>\n\t\t<string>TEAM000000.com.acme.app</string>\n\t\t<key>aps-environment</key>\n\t\t<string>production</string>\n{icloud}\t\t<key>get-task-allow</key>\n\t\t{task_allow}\n\t\t<key>keychain-access-groups</key>\n\t\t<array/>\n\t</dict>\n\t<key>ExpirationDate</key>\n\t<date>2027-01-01T00:00:00Z</date>\n\t<key>Name</key>\n\t<string>Acme App Store</string>\n{devices}{all_devices}\t<key>TeamIdentifier</key>\n\t<array>\n\t\t<string>TEAM000000</string>\n\t</array>\n\t<key>TeamName</key>\n\t<string>Example Team</string>\n\t<key>TimeToLive</key>\n\t<integer>365</integer>\n\t<key>UUID</key>\n\t<string>00000000-0000-0000-0000-000000000001</string>\n\t<key>Version</key>\n\t<integer>1</integer>\n</dict>\n</plist>",
        certs = certs.join("\n")
    )
}

pub fn wrap_cms(xml: &str) -> Vec<u8> {
    let mut out = vec![
        0x30, 0x82, 0x0a, 0x00, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01,
    ];
    out.extend_from_slice(xml.as_bytes());
    out.extend_from_slice(&[0xa0, 0x82, 0x01, 0x00, 0x30, 0x82, 0x00, 0x10]);
    out
}

pub fn build_profile(options: &ProfileOptions) -> String {
    base64::engine::general_purpose::STANDARD.encode(wrap_cms(&profile_xml(options)))
}
