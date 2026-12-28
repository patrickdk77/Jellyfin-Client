use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError};

use hickory_resolver::TokioResolver;
use hickory_resolver::config::ServerOrderingStrategy;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::net::{DnsError, NetError};
use hickory_resolver::proto::op::ResponseCode;
use hickory_resolver::proto::rr::rdata::svcb::{SVCB, SvcParamKey, SvcParamValue};
use hickory_resolver::proto::rr::{Name, RData, Record, RecordType};
use hickory_resolver::system_conf::read_system_conf;
use hpke::aead::{Aead, AeadCtxR, AeadCtxS, AesGcm128, AesGcm256, ChaCha20Poly1305};
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable, setup_receiver, setup_sender};
use rustls::client::danger::ServerCertVerifier;
use rustls::client::{EchConfig, EchMode};
use rustls::crypto::hpke::{
    EncapsulatedSecret, Hpke, HpkeOpener, HpkePrivateKey, HpkePublicKey, HpkeSealer, HpkeSuite,
};
use rustls::internal::msgs::codec::Codec;
use rustls::internal::msgs::enums::{HpkeAead, HpkeKdf, HpkeKem};
use rustls::internal::msgs::handshake::HpkeSymmetricCipherSuite;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, PeerIncompatible, StreamOwned};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, DefaultConnector, Either, LazyBuffers, NextTimeout, TcpConnector, Transport,
    TransportAdapter, time,
};

use super::*;

const LOOKUP_LIMIT: Duration = Duration::from_secs(2);
const SHORTEST_TTL: Duration = Duration::from_secs(60);
const FAILED_LOOKUP_TTL: Duration = Duration::from_secs(300);

type HttpResult<T> = std::result::Result<T, ureq::Error>;
type TlsResult<T> = std::result::Result<T, rustls::Error>;
type Known = Arc<Mutex<Entry>>;

static KNOWN: LazyLock<Mutex<HashMap<(String, u16), Known>>> = LazyLock::new(Mutex::default);

#[derive(Clone)]
struct Key {
    list: Vec<u8>,
    config: Arc<ClientConfig>,
}

impl Key {
    /// Returns no key if the list has none that can be used.
    fn new(list: &[u8]) -> TlsResult<Option<Self>> {
        let verifier = rustls_platform_verifier::Verifier::new(CRYPTO.clone())?;
        Ok(Self::with_verifier(list, Arc::new(verifier)))
    }

    fn with_verifier(list: &[u8], verifier: Arc<dyn ServerCertVerifier>) -> Option<Self> {
        let ech = EchConfig::new(list.into(), &[&AES_128, &AES_256, &CHACHA20]).ok()?;
        let config = ClientConfig::builder_with_provider(CRYPTO.clone())
            .with_ech(EchMode::Enable(ech))
            .ok()?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        let config = Arc::new(config);
        // rustls checks the public key only when a connection uses it.
        ClientConnection::new(config.clone(), ServerName::try_from("example.com").ok()?).ok()?;
        Some(Self {
            list: list.to_owned(),
            config,
        })
    }
}

enum Lookup {
    Answer {
        lists: Vec<Vec<u8>>,
        until: Instant,
    },
    /// The DNS server reports a failure. It does that too if the DNSSEC signature is wrong.
    Failed,
    /// There is no answer, so nobody knows if the server has a key.
    Unknown,
}

#[derive(Default)]
struct Entry {
    key: Option<Key>,
    until: Option<Instant>,
    refused: bool,
}

impl Entry {
    fn key(&mut self, now: Instant, look_up: impl FnOnce() -> Lookup) -> io::Result<Option<Key>> {
        if self.until.is_none_or(|until| until <= now) {
            self.refused = true;
            self.until = Some(match look_up() {
                Lookup::Answer { lists, until } => {
                    self.replace(&lists)?;
                    until.max(now + SHORTEST_TTL)
                }
                Lookup::Failed if self.key.is_none() => {
                    return Err(io::Error::other(t!(
                        "the DNS server cannot confirm if this server has an ECH key"
                    )));
                }
                Lookup::Failed | Lookup::Unknown => now + FAILED_LOOKUP_TTL,
            });
            self.refused = false;
        }
        Ok(self.key.clone())
    }

    /// Fails if there are keys, but none that the app can use. To connect without ECH would show the name.
    fn replace(&mut self, lists: &[Vec<u8>]) -> io::Result<()> {
        let mut new = None;
        for list in lists {
            new = match &self.key {
                Some(old) if old.list == *list => Some(old.clone()),
                _ => Key::new(list).map_err(io::Error::other)?,
            };
            if new.is_some() {
                break;
            }
        }
        if new.is_none() && !lists.is_empty() {
            return Err(io::Error::other(t!("the ECH key of this server cannot be used")));
        }
        self.key = new;
        Ok(())
    }
}

/// Whether the last connection was meant to hide the name, so that no other one may show it.
pub(super) fn hides_name(url: &Url) -> bool {
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.get(&(host, port)).cloned().is_some_and(|known| {
        let entry = known.lock().unwrap_or_else(PoisonError::into_inner);
        entry.refused || entry.key.is_some()
    })
}

/// A server with an ECH key, so its name can be hidden.
pub(super) struct Hidden {
    name: ServerName<'static>,
    known: Known,
    key: Key,
}

impl Hidden {
    pub(super) fn find(host: &str, port: u16) -> io::Result<Option<Self>> {
        let Ok(name @ ServerName::DnsName(_)) = ServerName::try_from(host) else {
            return Ok(None);
        };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        // A `.local` name is for the home network, not for a DNS server.
        if !host.contains('.') || host.ends_with(".local") {
            return Ok(None);
        }
        let known = KNOWN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry((host.clone(), port))
            .or_default()
            .clone();
        let key = known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .key(Instant::now(), || look_up(&host, port))?;
        Ok(key.map(|key| Self {
            name: name.to_owned(),
            known,
            key,
        }))
    }

    /// Returns no stream if the server has switched ECH off.
    pub(super) fn connect<S: Read + Write>(
        self,
        open: impl Fn() -> io::Result<S>,
    ) -> io::Result<Option<StreamOwned<ClientConnection, S>>> {
        let mut config = self.key.config;
        let mut renewed = false;
        loop {
            let mut stream = open()?;
            let mut connection = ClientConnection::new(config, self.name.clone()).map_err(io::Error::other)?;
            let Err(error) = connection.complete_io(&mut stream) else {
                return Ok(Some(StreamOwned::new(connection, stream)));
            };
            // rustls reports this only after it has checked the certificate for the public name.
            let Some(rustls::Error::PeerIncompatible(PeerIncompatible::ServerRejectedEncryptedClientHello(keys))) =
                error.get_ref().and_then(|error| error.downcast_ref())
            else {
                return Err(error);
            };
            let mut entry = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            entry.replace(&keys.iter().map(Codec::get_encoding).collect::<Vec<_>>())?;
            match &entry.key {
                None => return Ok(None),
                Some(_) if renewed => {
                    return Err(io::Error::other(t!("the server refused the ECH key that it sent")));
                }
                Some(key) => config = key.config.clone(),
            }
            renewed = true;
        }
    }
}

fn look_up(host: &str, port: u16) -> Lookup {
    ask_dns(host, port).unwrap_or(Lookup::Unknown)
}

fn ask_dns(host: &str, port: u16) -> Option<Lookup> {
    let host = Name::from_ascii(format!("{host}.")).ok()?;
    let name = if port == 443 {
        host.clone()
    } else {
        Name::from_ascii(format!("_{port}._https.{host}")).ok()?
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let answer = runtime.block_on(async {
        let (config, mut options) = read_system_conf().ok()?;
        options.server_ordering_strategy = ServerOrderingStrategy::UserProvidedOrder;
        // Windows may show a firewall prompt when a program picks the port itself.
        options.os_port_selection = cfg!(windows);
        let resolver = TokioResolver::builder_with_config(config, TokioRuntimeProvider::default())
            .with_options(options)
            .build()
            .ok()?;
        tokio::time::timeout(LOOKUP_LIMIT, resolver.lookup(name, RecordType::HTTPS))
            .await
            .ok()
    })?;
    Some(match answer {
        Ok(found) => Lookup::Answer {
            lists: choose(found.answers(), &host, port),
            until: found.valid_until(),
        },
        Err(NetError::Dns(DnsError::NoRecordsFound(none))) => Lookup::Answer {
            lists: Vec::new(),
            until: Instant::now() + Duration::from_secs(none.negative_ttl.unwrap_or_default().into()),
        },
        Err(NetError::Dns(DnsError::ResponseCode(ResponseCode::ServFail))) => Lookup::Failed,
        Err(_) => Lookup::Unknown,
    })
}

/// The ECH keys for the addresses the app connects to anyway, best first.
fn choose(answers: &[Record], host: &Name, port: u16) -> Vec<Vec<u8>> {
    let mut records: Vec<(&Name, &SVCB)> = answers
        .iter()
        .filter_map(|record| match &record.data {
            RData::HTTPS(https) => Some((&record.name, &https.0)),
            _ => None,
        })
        .collect();
    if records.iter().any(|(_, record)| record.svc_priority == 0) {
        return Vec::new();
    }
    records.retain(|(owner, record)| {
        let target = if record.target_name.is_root() {
            owner
        } else {
            &record.target_name
        };
        // An owner other than the host is where a CNAME leads, so its addresses are the ones of the host.
        (target == host || port == 443 && target == *owner)
            && record.svc_params.iter().all(|(_, value)| match value {
                SvcParamValue::Port(other) => *other == port,
                SvcParamValue::Mandatory(keys) => keys.0.iter().all(|key| *key <= SvcParamKey::Ipv6Hint),
                _ => true,
            })
    });
    records.sort_by_key(|(_, record)| record.svc_priority);
    records
        .iter()
        .flat_map(|(_, record)| &record.svc_params)
        .filter_map(|(_, value)| match value {
            SvcParamValue::EchConfigList(list) => Some(list.0.clone()),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Default)]
pub(super) struct EchConnector {
    stock: DefaultConnector,
    tcp: TcpConnector,
}

impl Connector for EchConnector {
    type Out = Either<Box<dyn Transport>, HiddenTransport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<()>) -> HttpResult<Option<Self::Out>> {
        // The connection for ECH does not go through a proxy, and the DNS must not see a name that a proxy looks up.
        let direct = details
            .config
            .proxy()
            .is_none_or(|proxy| proxy.is_no_proxy(details.uri));
        let hidden = match details.uri.host() {
            Some(host) if details.needs_tls() && direct => Hidden::find(host, details.uri.port_u16().unwrap_or(443))?,
            _ => None,
        };
        // The time limit of the connection starts after the lookup.
        let started = Instant::now();
        let details = &ConnectionDetails {
            uri: details.uri,
            addrs: details.addrs.clone(),
            config: details.config,
            request_level: details.request_level,
            resolver: details.resolver,
            now: (details.current_time)(),
            timeout: details.timeout,
            current_time: details.current_time.clone(),
            run_connector: details.run_connector.clone(),
            register_shutdown: details.register_shutdown.clone(),
        };
        if let Some(hidden) = hidden {
            let stream = hidden.connect(|| {
                let socket = Connector::<()>::connect(&self.tcp, details, None)
                    .and_then(|socket| socket.ok_or(ureq::Error::ConnectionFailed))
                    .map_err(ureq::Error::into_io)?;
                let mut socket = TransportAdapter::new(socket.boxed(), details.current_time.clone());
                let mut timeout = details.timeout;
                if let time::Duration::Exact(limit) = &mut timeout.after {
                    *limit = limit.saturating_sub(started.elapsed());
                }
                socket.set_timeout(timeout);
                Ok(socket)
            })?;
            if let Some(stream) = stream {
                let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
                return Ok(Some(Either::B(HiddenTransport { buffers, stream })));
            }
        }
        Ok(self.stock.connect(details, chained)?.map(Either::A))
    }
}

pub(super) struct HiddenTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for HiddenTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HiddenTransport").finish_non_exhaustive()
    }
}

impl Transport for HiddenTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> HttpResult<()> {
        self.stream.sock.set_timeout(timeout);
        Ok(self.stream.write_all(&self.buffers.output()[..amount])?)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> HttpResult<bool> {
        self.stream.sock.set_timeout(timeout);
        let amount = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.sock.get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

static AES_128: Suite<AesGcm128> = Suite(HpkeAead::AES_128_GCM, PhantomData);
static AES_256: Suite<AesGcm256> = Suite(HpkeAead::AES_256_GCM, PhantomData);
static CHACHA20: Suite<ChaCha20Poly1305> = Suite(HpkeAead::CHACHA20_POLY_1305, PhantomData);

struct Suite<A>(HpkeAead, PhantomData<A>);

struct Sealer<A: Aead>(AeadCtxS<A, HkdfSha256, X25519HkdfSha256>);

struct Opener<A: Aead>(AeadCtxR<A, HkdfSha256, X25519HkdfSha256>);

fn failed(error: hpke::HpkeError) -> rustls::Error {
    rustls::Error::General(format!("HPKE: {error}"))
}

impl<A> fmt::Debug for Suite<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Suite").field(&self.0).finish()
    }
}

impl<A: Aead> fmt::Debug for Sealer<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealer").finish_non_exhaustive()
    }
}

impl<A: Aead> fmt::Debug for Opener<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Opener").finish_non_exhaustive()
    }
}

impl<A: Aead + Send + Sync + 'static> HpkeSealer for Sealer<A> {
    fn seal(&mut self, aad: &[u8], plaintext: &[u8]) -> TlsResult<Vec<u8>> {
        self.0.seal(plaintext, aad).map_err(failed)
    }
}

impl<A: Aead + Send + Sync + 'static> HpkeOpener for Opener<A> {
    fn open(&mut self, aad: &[u8], ciphertext: &[u8]) -> TlsResult<Vec<u8>> {
        self.0.open(ciphertext, aad).map_err(failed)
    }
}

impl<A: Aead + Send + Sync + 'static> Hpke for Suite<A> {
    fn seal(
        &self,
        info: &[u8],
        aad: &[u8],
        plaintext: &[u8],
        pub_key: &HpkePublicKey,
    ) -> TlsResult<(EncapsulatedSecret, Vec<u8>)> {
        let (secret, mut sealer) = self.setup_sealer(info, pub_key)?;
        Ok((secret, sealer.seal(aad, plaintext)?))
    }

    fn setup_sealer(
        &self,
        info: &[u8],
        pub_key: &HpkePublicKey,
    ) -> TlsResult<(EncapsulatedSecret, Box<dyn HpkeSealer>)> {
        let key = Deserializable::from_bytes(&pub_key.0).map_err(failed)?;
        let (secret, context) =
            setup_sender::<A, HkdfSha256, X25519HkdfSha256>(&OpModeS::Base, &key, info).map_err(failed)?;
        Ok((
            EncapsulatedSecret(secret.to_bytes().to_vec()),
            Box::new(Sealer::<A>(context)),
        ))
    }

    fn open(
        &self,
        enc: &EncapsulatedSecret,
        info: &[u8],
        aad: &[u8],
        ciphertext: &[u8],
        secret_key: &HpkePrivateKey,
    ) -> TlsResult<Vec<u8>> {
        self.setup_opener(enc, info, secret_key)?.open(aad, ciphertext)
    }

    fn setup_opener(
        &self,
        enc: &EncapsulatedSecret,
        info: &[u8],
        secret_key: &HpkePrivateKey,
    ) -> TlsResult<Box<dyn HpkeOpener>> {
        let key = Deserializable::from_bytes(secret_key.secret_bytes()).map_err(failed)?;
        let secret = Deserializable::from_bytes(&enc.0).map_err(failed)?;
        let context = setup_receiver(&OpModeR::Base, &key, &secret, info).map_err(failed)?;
        Ok(Box::new(Opener::<A>(context)))
    }

    fn generate_key_pair(&self) -> TlsResult<(HpkePublicKey, HpkePrivateKey)> {
        let (private, public) = X25519HkdfSha256::gen_keypair();
        Ok((
            HpkePublicKey(public.to_bytes().to_vec()),
            private.to_bytes().to_vec().into(),
        ))
    }

    fn suite(&self) -> HpkeSuite {
        HpkeSuite {
            kem: HpkeKem::DHKEM_X25519_HKDF_SHA256,
            sym: HpkeSymmetricCipherSuite {
                kdf_id: HpkeKdf::HKDF_SHA256,
                aead_id: self.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::thread;

    use hickory_resolver::proto::rr::rdata::HTTPS;
    use hickory_resolver::proto::rr::rdata::svcb::{EchConfigList, Mandatory};
    use rustls::client::WebPkiServerVerifier;
    use rustls::internal::msgs::base::PayloadU16;
    use rustls::internal::msgs::handshake::{EchConfigContents, EchConfigPayload, HpkeKeyConfig};
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use rustls::{RootCertStore, ServerConfig, ServerConnection};
    use ureq::Proxy;
    use ureq::config::Config;
    use ureq::http::Uri;
    use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};

    use super::*;

    /// Valid for public.example.com and server.example.com until 2126.
    const CERTIFICATE: &str = "\
-----BEGIN CERTIFICATE-----
MIIBpjCCAU2gAwIBAgIUGmdRX766VOHe8S3APZfdGzuelmowCgYIKoZIzj0EAwIw
DzENMAsGA1UEAwwEVGVzdDAgFw0yNjEyMjQwMDI1MjRaGA8yMTI2MTEzMDAwMjUy
NFowDzENMAsGA1UEAwwEVGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABL0q
O3LSOo41Chdg3S+8betxNZVO0YnxEtu7dV8FtSIFVPdzm+k9PQCjMbhZ8Yb34xED
kdLOThldmBCoBWXWSN+jgYQwgYEwHQYDVR0OBBYEFPJ2TXBjClj79RqXNPrUahki
9+88MB8GA1UdIwQYMBaAFPJ2TXBjClj79RqXNPrUahki9+88MDEGA1UdEQQqMCiC
EnB1YmxpYy5leGFtcGxlLmNvbYISc2VydmVyLmV4YW1wbGUuY29tMAwGA1UdEwEB
/wQCMAAwCgYIKoZIzj0EAwIDRwAwRAIgYqBOVw795AcKk641ylIq6nNnh+8DBpQ0
s4BnS5CmJWcCIBmBICzhfCPwunUu4Fn8MoUFbBTQVZxvNKVNFUkNo8Wj
-----END CERTIFICATE-----";
    const PRIVATE_KEY: &str = "\
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgG5jYayp7RC11tuG1
5pOywBwsTGjmQ5193awoIcz3sCehRANCAAS9Kjty0jqONQoXYN0vvG3rcTWVTtGJ
8RLbu3VfBbUiBVT3c5vpPT0AozG4WfGG9+MRA5HSzk4ZXZgQqAVl1kjf
-----END PRIVATE KEY-----";

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    }

    fn list(public_name: &str, key: Vec<u8>, kem: HpkeKem, aead: HpkeAead) -> Vec<u8> {
        vec![EchConfigPayload::V18(EchConfigContents {
            key_config: HpkeKeyConfig {
                config_id: 1,
                kem_id: kem,
                public_key: PayloadU16::new(key),
                symmetric_cipher_suites: vec![HpkeSymmetricCipherSuite {
                    kdf_id: HpkeKdf::HKDF_SHA256,
                    aead_id: aead,
                }],
            },
            maximum_name_length: 0,
            public_name: public_name.to_owned().try_into().unwrap(),
            extensions: Vec::new(),
        })]
        .get_encoding()
    }

    fn good_list(public_name: &str) -> Vec<u8> {
        let key = AES_128.generate_key_pair().unwrap().0.0;
        list(
            public_name,
            key,
            HpkeKem::DHKEM_X25519_HKDF_SHA256,
            HpkeAead::AES_128_GCM,
        )
    }

    fn verifier() -> Arc<dyn ServerCertVerifier> {
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(CERTIFICATE.as_bytes()).unwrap())
            .unwrap();
        WebPkiServerVerifier::builder_with_provider(roots.into(), CRYPTO.clone())
            .build()
            .unwrap()
    }

    #[test]
    fn suites_match_the_vectors_of_rfc_9180() {
        let info = hex("4f6465206f6e2061204772656369616e2055726e");
        let text = b"Beauty is truth, truth beauty";
        let suites: [(&dyn Hpke, HpkeAead, [&str; 4]); 3] = [
            (
                &AES_128,
                HpkeAead::AES_128_GCM,
                [
                    "4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8",
                    "37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431",
                    "f938558b5d72f1a23810b4be2ab4f84331acc02fc97babc53a52ae8218a355a96d8770ac83d07bea87e13c512a",
                    "af2d7e9ac9ae7e270f46ba1f975be53c09f8d875bdc8535458c2494e8a6eab251c03d0c22a56b8ca42c2063b84",
                ],
            ),
            (
                &AES_256,
                HpkeAead::AES_256_GCM,
                [
                    "497b4502664cfea5d5af0b39934dac72242a74f8480451e1aee7d6a53320333d",
                    "6c93e09869df3402d7bf231bf540fadd35cd56be14f97178f0954db94b7fc256",
                    "e5d84cd531cfb583096e7cfa9641bd3079cf3a91cda813c52deb5f512be9931980a41de125a925cdad859d5b7a",
                    "2c43aff25343fdbff864506f0818b9d87df84ea01b1a2144d23b4d40c26bf655fdf197fe40297a8aebeed5cc2d",
                ],
            ),
            (
                &CHACHA20,
                HpkeAead::CHACHA20_POLY_1305,
                [
                    "8057991eef8f1f1af18f4a9491d16a1ce333f695d4db8e38da75975c4478e0fb",
                    "1afa08d3dec047a643885163f1180476fa7ddb54c6a8029ea33f95796bf2ac4a",
                    "1c5250d8034ec2b784ba2cfd69dbdb8af406cfe3ff938e131f0def8c8b60b4db21993c62ce81883d2dd1b51a28",
                    "6b53c051e4199c518de79594e1c4ab18b96f081549d45ce015be002090bb119e85285337cc95ba5f59992dc98c",
                ],
            ),
        ];
        for (suite, aead, [private, secret, first, second]) in suites {
            assert_eq!(suite.suite().sym.aead_id, aead);
            let (private, secret) = (hex(private).into(), EncapsulatedSecret(hex(secret)));
            let mut opener = suite.setup_opener(&secret, &info, &private).unwrap();
            assert_eq!(opener.open(b"Count-0", &hex(first)).unwrap(), text);
            assert_eq!(opener.open(b"Count-1", &hex(second)).unwrap(), text);
            assert_eq!(
                suite.open(&secret, &info, b"Count-0", &hex(first), &private).unwrap(),
                text
            );

            let (public, private) = suite.generate_key_pair().unwrap();
            let (secret, mut sealer) = suite.setup_sealer(&info, &public).unwrap();
            let mut opener = suite.setup_opener(&secret, &info, &private).unwrap();
            for aad in [b"one", b"two"] {
                let sealed = sealer.seal(aad, text).unwrap();
                assert_eq!(opener.open(aad, &sealed).unwrap(), text);
            }
            let (secret, sealed) = suite.seal(&info, b"aad", text, &public).unwrap();
            assert_eq!(suite.open(&secret, &info, b"aad", &sealed, &private).unwrap(), text);
            assert!(suite.open(&secret, &info, b"other", &sealed, &private).is_err());
        }
    }

    #[test]
    fn only_records_for_the_same_address_are_used() {
        let name = |name: &str| Name::from_ascii(name).unwrap();
        let ech = |value: u8| {
            (
                SvcParamKey::EchConfigList,
                SvcParamValue::EchConfigList(EchConfigList(vec![value])),
            )
        };
        let port = |port| (SvcParamKey::Port, SvcParamValue::Port(port));
        let needs = |key| (SvcParamKey::Mandatory, SvcParamValue::Mandatory(Mandatory(vec![key])));
        let record = |owner: &str, priority, target: &str, params| {
            let https = HTTPS(SVCB::new(priority, name(target), params));
            Record::from_rdata(name(owner), 300, RData::HTTPS(https))
        };
        let host = name("server.example.com.");
        let on = |port, answers: &[Record]| choose(answers, &host, port);
        let host_record = |priority, target, params| record("server.example.com.", priority, target, params);

        assert_eq!(on(443, &[host_record(1, ".", vec![ech(1)])]), [[1]]);
        assert_eq!(on(443, &[host_record(1, "SERVER.example.com.", vec![ech(1)])]), [[1]]);
        assert_eq!(on(443, &[host_record(1, "other.example.com.", vec![ech(1)])]).len(), 0);
        assert_eq!(on(443, &[host_record(1, ".", vec![port(443), ech(1)])]), [[1]]);
        assert_eq!(on(443, &[host_record(1, ".", vec![port(8443), ech(1)])]).len(), 0);
        assert_eq!(on(443, &[host_record(1, ".", vec![])]).len(), 0);
        assert_eq!(
            on(
                443,
                &[host_record(1, ".", vec![needs(SvcParamKey::EchConfigList), ech(1)])]
            ),
            [[1]]
        );
        assert_eq!(
            on(
                443,
                &[host_record(1, ".", vec![needs(SvcParamKey::Unknown(9)), ech(1)])]
            )
            .len(),
            0
        );
        let both = [host_record(2, ".", vec![ech(2)]), host_record(1, ".", vec![ech(1)])];
        assert_eq!(on(443, &both), [[1], [2]]);
        let alias = [
            host_record(1, ".", vec![ech(1)]),
            host_record(0, "other.example.com.", vec![]),
        ];
        assert_eq!(on(443, &alias).len(), 0);
        assert_eq!(on(443, &[record("cdn.example.net.", 1, ".", vec![ech(1)])]), [[1]]);

        let own_port = |target| record("_8443._https.server.example.com.", 1, target, vec![ech(1)]);
        assert_eq!(on(8443, &[own_port("server.example.com.")]), [[1]]);
        assert_eq!(on(8443, &[own_port(".")]).len(), 0);
    }

    #[test]
    fn a_key_that_does_not_work_is_no_key() {
        let usable = |list: &[u8]| Key::with_verifier(list, verifier()).is_some();
        let key = AES_128.generate_key_pair().unwrap().0.0;
        let list = |key: &[u8], kem, aead| list("public.example.com", key.to_vec(), kem, aead);
        let x25519 = HpkeKem::DHKEM_X25519_HKDF_SHA256;
        for aead in [
            HpkeAead::AES_128_GCM,
            HpkeAead::AES_256_GCM,
            HpkeAead::CHACHA20_POLY_1305,
        ] {
            assert!(usable(&list(&key, x25519, aead)));
        }
        let good = list(&key, x25519, HpkeAead::AES_128_GCM);
        assert!(!usable(&[]));
        assert!(!usable(b"junk"));
        assert!(!usable(&good[..good.len() - 1]));
        assert!(!usable(&list(
            &key,
            HpkeKem::DHKEM_P256_HKDF_SHA256,
            HpkeAead::AES_128_GCM
        )));
        assert!(!usable(&list(&key, x25519, HpkeAead::Unknown(9))));
        assert!(!usable(&list(&key[1..], x25519, HpkeAead::AES_128_GCM)));
        assert!(!usable(&list(&[0; 32], x25519, HpkeAead::AES_128_GCM)));
    }

    #[derive(Clone, Copy)]
    enum Dns<'a> {
        NotAsked,
        Fails,
        Silent,
        Says(&'a [&'a [u8]], u64),
    }

    #[test]
    fn a_key_is_kept_until_its_time_ends() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let (one, two) = (good_list("public.example.com"), good_list("public.example.com"));
        let check = |entry: &mut Entry, now, dns: Dns, expected: Option<&Vec<u8>>| {
            let mut asked = false;
            let key = entry.key(at(now), || {
                asked = true;
                match dns {
                    Dns::Says(lists, until) => Lookup::Answer {
                        lists: lists.iter().map(|list| list.to_vec()).collect(),
                        until: at(until),
                    },
                    Dns::Silent => Lookup::Unknown,
                    _ => Lookup::Failed,
                }
            });
            let key = key.unwrap();
            assert_eq!(key.as_ref().map(|key| &key.list), expected, "at {now}");
            assert_eq!(asked, !matches!(dns, Dns::NotAsked), "at {now}");
            key.map(|key| key.config)
        };

        let mut entry = Entry::default();
        let first = check(&mut entry, 0, Dns::Says(&[&one], 100), Some(&one)).unwrap();
        check(&mut entry, 99, Dns::NotAsked, Some(&one));
        let again = check(&mut entry, 100, Dns::Says(&[b"junk", &one, &two], 101), Some(&one));
        assert!(Arc::ptr_eq(&again.unwrap(), &first));
        check(&mut entry, 159, Dns::NotAsked, Some(&one));
        check(&mut entry, 160, Dns::Fails, Some(&one));
        check(&mut entry, 459, Dns::NotAsked, Some(&one));
        check(&mut entry, 460, Dns::Says(&[&two], 460), Some(&two));
        check(&mut entry, 520, Dns::Says(&[], 520), None);
        check(&mut entry, 579, Dns::NotAsked, None);
        check(&mut entry, 580, Dns::Silent, None);
        check(&mut entry, 879, Dns::NotAsked, None);
        check(&mut entry, 880, Dns::Says(&[&one], 880), Some(&one));
        check(&mut entry, 940, Dns::Silent, Some(&one));
    }

    #[test]
    fn a_key_that_cannot_be_used_or_confirmed_is_never_ignored() {
        let now = Instant::now();
        let good = good_list("public.example.com");
        let answer = |lists: &[&[u8]]| Lookup::Answer {
            lists: lists.iter().map(|list| list.to_vec()).collect(),
            until: now + SHORTEST_TTL,
        };
        let mut entry = Entry::default();
        for _ in 0..2 {
            assert!(entry.key(now, || Lookup::Failed).is_err());
            assert!(entry.key(now, || answer(&[b"junk"])).is_err());
            assert!(entry.refused);
        }
        assert!(entry.key(now, || answer(&[b"junk", &good])).unwrap().is_some());
        assert!(!entry.refused);
        assert!(entry.replace(&[b"junk".to_vec()]).is_err());
        assert!(entry.replace(&[]).is_ok() && entry.key.is_none());
    }

    #[derive(Debug)]
    struct Loopback(u16);

    impl Resolver for Loopback {
        fn resolve(&self, _: &Uri, _: &Config, _: NextTimeout) -> HttpResult<ResolvedSocketAddrs> {
            let mut found = self.empty();
            found.push(SocketAddr::from((Ipv4Addr::LOCALHOST, self.0)));
            Ok(found)
        }
    }

    #[test]
    fn no_lookup_without_need() {
        let looked_up = |host: &str, port| KNOWN.lock().unwrap().contains_key(&(host.to_owned(), port));
        for host in [
            "192.0.2.1",
            "[2001:db8::1]",
            "localhost",
            "localhost.",
            "server",
            "server.local",
            "Server.Local.",
            "",
        ] {
            assert!(Hidden::find(host, 443).unwrap().is_none());
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            assert!(!looked_up(&host, 443), "{host}");
        }

        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        let ask = |proxy: Option<Proxy>, url: String| {
            let config = Agent::config_builder().tls_config(tls_config()).proxy(proxy).build();
            let agent = Agent::with_parts(config, EchConnector::default(), Loopback(closed.port()));
            assert!(agent.get(url).call().is_err());
        };
        ask(None, format!("http://plain.example.com:{}/", closed.port()));
        assert!(!looked_up("plain.example.com", closed.port()));
        let proxy = Proxy::new(&format!("http://{closed}")).unwrap();
        ask(Some(proxy), "https://proxied.example.com/".to_owned());
        assert!(!looked_up("proxied.example.com", 443));
    }

    /// Asks a server that does not know ECH. Returns the answer and the name that each connection showed.
    fn ask_plain_server(public_name: &str) -> (HttpResult<String>, Vec<String>, bool) {
        let config = ServerConfig::builder_with_provider(CRYPTO.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(CERTIFICATE.as_bytes()).unwrap()],
                PrivateKeyDer::from_pem_slice(PRIVATE_KEY.as_bytes()).unwrap(),
            )
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, names) = flume::unbounded();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut connection = ServerConnection::new(config.clone()).unwrap();
                let _ = connection.complete_io(&mut stream);
                sender
                    .send(connection.server_name().unwrap_or_default().to_owned())
                    .unwrap();
                let mut stream = StreamOwned::new(connection, stream);
                if matches!(stream.read(&mut [0; 4096]), Ok(1..)) {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
                }
            }
        });

        let entry = Entry {
            key: Key::with_verifier(&good_list(public_name), verifier()),
            until: Some(Instant::now() + Duration::from_secs(60)),
            refused: false,
        };
        let known = Known::new(Mutex::new(entry));
        KNOWN
            .lock()
            .unwrap()
            .insert(("server.example.com".to_owned(), port), known.clone());
        let certificate = ureq::tls::Certificate::from_pem(CERTIFICATE.as_bytes()).unwrap();
        let config = Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(20)))
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::from([certificate]))
                    .unversioned_rustls_crypto_provider(CRYPTO.clone())
                    .build(),
            )
            .build();
        let agent = Agent::with_parts(config, EchConnector::default(), Loopback(port));
        let answer = agent
            .get(format!("https://server.example.com:{port}/"))
            .call()
            .and_then(|mut answer| answer.body_mut().read_to_string());
        let still_hidden = known.lock().unwrap().key.is_some();
        // The server takes one connection after the other, so an empty one marks the end.
        drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
        (
            answer,
            names.iter().take_while(|name| !name.is_empty()).collect(),
            still_hidden,
        )
    }

    #[test]
    fn a_server_that_switched_ech_off_is_asked_without_it() {
        let (answer, names, still_hidden) = ask_plain_server("public.example.com");
        assert_eq!(answer.unwrap(), "hello");
        assert_eq!(names, ["public.example.com", "server.example.com"]);
        assert!(!still_hidden);
    }

    #[test]
    fn a_wrong_certificate_never_shows_the_name() {
        let (answer, names, still_hidden) = ask_plain_server("wrong.example.com");
        assert!(answer.unwrap_err().to_string().contains("certificate"));
        assert_eq!(names, ["wrong.example.com"]);
        assert!(still_hidden);
    }

    #[test]
    fn a_shutdown_closes_the_connection_that_hides_the_name() {
        let server = ServerConfig::builder_with_provider(CRYPTO.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(CERTIFICATE.as_bytes()).unwrap()],
                PrivateKeyDer::from_pem_slice(PRIVATE_KEY.as_bytes()).unwrap(),
            )
            .unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        // rustls has no server with ECH, so the connection of this key does without.
        let config = ClientConfig::builder_with_provider(CRYPTO.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(verifier())
            .with_no_client_auth();
        let key = Key {
            list: Vec::new(),
            config: Arc::new(config),
        };
        let entry = Entry {
            key: Some(key),
            until: Some(Instant::now() + Duration::from_secs(60)),
            refused: false,
        };
        let known = Known::new(Mutex::new(entry));
        KNOWN
            .lock()
            .unwrap()
            .insert(("server.example.com".to_owned(), port), known);
        let config = Agent::config_builder().proxy(None).tls_config(tls_config()).build();
        let agent = Agent::with_parts(config, EchConnector::default(), Loopback(port));
        let asking = {
            let agent = agent.clone();
            thread::spawn(move || agent.get(format!("https://server.example.com:{port}/")).call())
        };
        let stream = listener.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut stream = StreamOwned::new(ServerConnection::new(Arc::new(server)).unwrap(), stream);
        assert!(stream.read(&mut [0; 4096]).unwrap() > 0);

        agent.shutdown();
        let has_ended = crate::api::tests::has_ended(&mut stream.sock);
        drop(stream);
        assert!(has_ended);
        assert!(asking.join().unwrap().is_err());
    }

    #[test]
    fn plain_http_is_not_tried_for_a_server_with_ech() {
        for (refused, key) in [(false, false), (true, false), (false, true)] {
            let (base, log) = crate::api::tests::fake_server(|_, _| {
                crate::api::tests::reply("200 OK", r#"{"Id":"server","ProductName":"Jellyfin Server"}"#)
            });
            let base = Url::parse(&base).unwrap();
            let (host, port) = (base.host_str().unwrap(), base.port().unwrap());
            let entry = Entry {
                key: Key::with_verifier(&good_list("public.example.com"), verifier()).filter(|_| key),
                until: None,
                refused,
            };
            let known = Known::new(Mutex::new(entry));
            KNOWN.lock().unwrap().insert((host.to_owned(), port), known);
            let connected = Client::connect(&format!("{host}:{port}"), "device").is_ok();
            assert_eq!(connected, !refused && !key);
            let plain = log
                .lock()
                .unwrap()
                .iter()
                .filter(|text| text.starts_with("GET"))
                .count();
            assert_eq!(plain, usize::from(connected));
        }
    }
}
