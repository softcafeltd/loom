use std::path::PathBuf;

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, KeyPair,
};
use time::{Duration, OffsetDateTime};

use crate::TempDir;

const LIFETIME_APPLE_ACCEPTS: Duration = Duration::days(365);

pub struct Identity {
    pub cert_pem: String,
    pub key_pem: String,
}

pub struct Authority {
    dir: TempDir,
    issuer: CertifiedIssuer<'static, KeyPair>,
}

impl Default for Authority {
    fn default() -> Self {
        let mut params = params_until(a_year_from_yesterday());
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name = named(&format!("Test CA {}", uuid::Uuid::new_v4()));
        let issuer = CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap();
        let authority = Self {
            dir: TempDir::new("authority"),
            issuer,
        };
        authority.write("ca.pem", &authority.pem());
        authority
    }
}

impl Authority {
    pub fn pem(&self) -> String {
        self.issuer.pem()
    }

    pub fn pem_file(&self) -> PathBuf {
        self.dir.path().join("ca.pem")
    }

    pub fn write(&self, name: &str, pem: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, pem).unwrap();
        path
    }

    pub fn sign(&self, name: &str) -> Identity {
        self.sign_until(name, a_year_from_yesterday())
    }

    pub fn sign_expired(&self, name: &str) -> Identity {
        self.sign_until(name, OffsetDateTime::now_utc() - Duration::days(1))
    }

    fn sign_until(&self, name: &str, end: OffsetDateTime) -> Identity {
        let mut params = params_until(end);
        params.subject_alt_names = CertificateParams::new(vec![name.to_owned()])
            .unwrap()
            .subject_alt_names;
        params.distinguished_name = named(name);
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        let key = KeyPair::generate().unwrap();
        Identity {
            cert_pem: params.signed_by(&key, &self.issuer).unwrap().pem(),
            key_pem: key.serialize_pem(),
        }
    }
}

fn a_year_from_yesterday() -> OffsetDateTime {
    OffsetDateTime::now_utc() - Duration::days(1) + LIFETIME_APPLE_ACCEPTS
}

fn params_until(end: OffsetDateTime) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.not_before = end - LIFETIME_APPLE_ACCEPTS;
    params.not_after = end;
    params
}

fn named(name: &str) -> DistinguishedName {
    let mut full = DistinguishedName::new();
    full.push(DnType::CommonName, name);
    full
}
