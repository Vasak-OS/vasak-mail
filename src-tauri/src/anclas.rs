//! Las **anclas de confianza S/MIME** desde la mirada de la ventana: la lista
//! curada que se empaqueta con la aplicación y el estado de confianza de cada
//! una en la cuenta.
//!
//! Esta capa **no valida cadenas ni decide confianza**: eso lo hace el motor
//! X.509 de `vasak-accounts` (`sync/src/smime_sign/trust.rs`, vasak-mail#100), y
//! el almacén por cuenta —contra el que se valida— vive en el mismo servicio
//! (tabla SQLCipher V22, D-Bus `AddSmimeTrustAnchor`/`RemoveSmimeTrustAnchor`/
//! `ListSmimeTrustAnchors` de la interfaz `AccountsStore`). Acá sólo:
//!
//! 1. **Se parsea la lista curada** (derivada de CCADB/Mozilla) que viene
//!    embebida en el binario, y **se filtra por propósito**: una entrada que no
//!    lleva el bit de confianza de correo (`email`/`S/MIME`) **se descarta**, para
//!    no ofrecer nunca como ancla S/MIME una raíz que no es de correo (p. ej. una
//!    raíz web-PKI/TLS). Es una guarda de seguridad, no una comodidad.
//! 2. **Se reconcilia el estado**: una ancla del catálogo está «confiada» si su
//!    huella —SHA-256 del DER, igual que la computa el almacén— aparece entre las
//!    anclas de la cuenta. Las anclas de la cuenta que **no** están en el catálogo
//!    (una CA propia que importó la persona) se muestran como «propias».
//!
//! «Confiar» una ancla del catálogo es mandarle su DER a `AddSmimeTrustAnchor`;
//! «desconfiar» es `RemoveSmimeTrustAnchor` por su huella. El certificado viaja
//! **opaco**: no se parsea X.509 acá (no hay `x509-cert` en esta ventana), lo
//! valida el almacén al agregarlo.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// La lista curada tal como se empaqueta, **embebida en el binario**: versionada
/// en el repo, sin lectura de disco ni red en tiempo de ejecución, atómica con la
/// aplicación. Cómo se obtiene y se regenera desde CCADB está en
/// `data/smime-anchors/README.md`.
pub(crate) const CATALOG_JSON: &str = include_str!("../data/smime-anchors/catalog.json");

/// La lista curada ya parseada y cacheada. Se parsea una sola vez, la primera que
/// se la pide. Si el catálogo embebido no parseara —un error de autoría que la
/// prueba del catálogo real caza—, queda vacío: sin anclas curadas la ventana
/// sigue andando (la persona puede importar la suya) y nunca se ofrece basura.
pub fn catalog() -> &'static [CuratedAnchor] {
    use std::sync::OnceLock;
    static CATALOG: OnceLock<Vec<CuratedAnchor>> = OnceLock::new();
    CATALOG
        .get_or_init(|| parse_catalog(CATALOG_JSON).unwrap_or_default().anchors)
        .as_slice()
}

/// Una ancla de la lista curada, ya lista para mostrar y para confiar: el DER del
/// certificado y su huella derivada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CuratedAnchor {
    /// Quién opera la CA (CCADB «CA Owner»).
    pub owner: String,
    /// El nombre legible del certificado raíz (CCADB «Certificate Name»).
    pub display_name: String,
    /// El vencimiento (`notAfter`), en RFC 3339, tal como vino en la lista.
    pub not_after: String,
    /// La huella SHA-256 del DER, en hexadecimal minúscula. Es la misma que
    /// devuelve `ListSmimeTrustAnchors`, así que empareja el estado de confianza.
    pub fingerprint: String,
    /// El certificado en DER, para mandarlo a `AddSmimeTrustAnchor`.
    pub der: Vec<u8>,
}

/// Una ancla tal como la devuelve el almacén de la cuenta
/// (`ListSmimeTrustAnchors`): huella, `Subject` legible y vencimiento.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccountAnchor {
    pub fingerprint: String,
    pub subject: String,
    pub not_after: String,
}

/// Lo que ve la ventana de cada ancla: su identidad, su vencimiento y si la
/// cuenta la tiene confiada. `from_catalog` distingue las de la lista curada de
/// las que importó la persona.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnchorView {
    pub fingerprint: String,
    pub owner: String,
    pub display_name: String,
    pub not_after: String,
    pub trusted: bool,
    pub from_catalog: bool,
}

/// Una entrada de la lista curada que se descartó al parsear, con el motivo. En
/// la lista que se embebe tiene que estar **vacía**: una entrada con el propósito
/// de correo pero un PEM ilegible es un error de autoría, y una prueba sobre el
/// catálogo real lo caza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedAnchor {
    pub display_name: String,
    pub reason: String,
}

/// El resultado de parsear la lista curada: las anclas usables (con el propósito
/// de correo y un DER legible) y las descartadas con su motivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogParse {
    pub anchors: Vec<CuratedAnchor>,
    pub skipped: Vec<SkippedAnchor>,
}

/// La forma del archivo `catalog.json`. Derivada de las columnas de CCADB; cómo
/// se arma está en `data/smime-anchors/README.md`.
#[derive(Debug, Deserialize)]
struct RawCatalog {
    #[serde(default)]
    anchors: Vec<RawAnchor>,
}

#[derive(Debug, Deserialize)]
struct RawAnchor {
    #[serde(default)]
    owner: String,
    #[serde(default)]
    display_name: String,
    /// Los bits de confianza de CCADB. Sólo se queda la entrada si incluye el de
    /// correo (`email`/`S/MIME`); ver [`has_email_purpose`].
    #[serde(default)]
    trust_bits: Vec<String>,
    #[serde(default)]
    not_after: String,
    #[serde(default)]
    certificate_pem: String,
}

/// Si un conjunto de bits de confianza de CCADB habilita el propósito de correo
/// (S/MIME). Se compara sin distinguir mayúsculas ni espacios, y se aceptan las
/// grafías que aparecen en los informes de CCADB/Mozilla.
fn has_email_purpose(trust_bits: &[String]) -> bool {
    trust_bits.iter().any(|bit| {
        let bit = bit.trim().to_ascii_lowercase();
        matches!(bit.as_str(), "email" | "s/mime" | "smime")
    })
}

/// La huella de un certificado DER: SHA-256 en hexadecimal minúscula. Es
/// **exactamente** lo que computa el almacén (`hex_lower(Sha256::digest(der))` en
/// `vasak-accounts`), para que el estado de confianza empareje por huella.
pub fn fingerprint_hex(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    let mut salida = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Siempre dos dígitos por byte: `write!` con `{:02x}` sobre un `String`
        // no puede fallar.
        use std::fmt::Write as _;
        let _ = write!(salida, "{byte:02x}");
    }
    salida
}

/// Extrae el DER de un único bloque PEM `CERTIFICATE`. Estricto a propósito: un
/// PEM del catálogo que no tenga exactamente un bloque de certificado es un error
/// de autoría. El contenido entre las guardas se limpia de espacios y saltos de
/// línea antes de decodificar base64 (estándar, con relleno).
pub fn pem_to_der(pem: &str) -> Result<Vec<u8>, String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";

    let inicio = pem
        .find(BEGIN)
        .ok_or_else(|| "falta la guarda BEGIN CERTIFICATE".to_string())?;
    let resto = &pem[inicio + BEGIN.len()..];
    let fin = resto
        .find(END)
        .ok_or_else(|| "falta la guarda END CERTIFICATE".to_string())?;
    // Un segundo bloque sería ambiguo: un PEM de una ancla lleva un solo cert.
    if resto[fin + END.len()..].contains(BEGIN) {
        return Err("el PEM tiene más de un bloque CERTIFICATE".to_string());
    }
    let cuerpo: String = resto[..fin].split_whitespace().collect();
    if cuerpo.is_empty() {
        return Err("el bloque CERTIFICATE está vacío".to_string());
    }
    base64::engine::general_purpose::STANDARD
        .decode(cuerpo.as_bytes())
        .map_err(|e| format!("el base64 del certificado no decodifica: {e}"))
}

/// Normaliza el certificado que importó la persona a DER: si el contenido es un
/// PEM (lleva la guarda `BEGIN CERTIFICATE`) se decodifica; si no, se toma como
/// DER crudo y viaja tal cual. Quién decide si es un certificado válido es el
/// almacén (`AddSmimeTrustAnchor` devuelve `InvalidArgs` si no lo es): acá sólo se
/// desenvuelve el PEM para no mandar texto base64 donde el almacén espera DER.
pub fn any_to_der(bytes: &[u8]) -> Result<Vec<u8>, String> {
    match std::str::from_utf8(bytes) {
        Ok(texto) if texto.contains("-----BEGIN CERTIFICATE-----") => pem_to_der(texto),
        // No es texto, o es texto sin guardas PEM: se asume DER y lo juzga el almacén.
        _ => Ok(bytes.to_vec()),
    }
}

/// Parsea la lista curada embebida. Descarta —filtra— las entradas sin el
/// propósito de correo (guarda de seguridad), y **separa** las que tienen el
/// propósito pero un PEM ilegible como [`CatalogParse::skipped`], para que una
/// prueba sobre el catálogo real exija que no haya ninguna.
pub fn parse_catalog(json: &str) -> Result<CatalogParse, String> {
    let crudo: RawCatalog =
        serde_json::from_str(json).map_err(|e| format!("el catálogo no es JSON válido: {e}"))?;

    let mut salida = CatalogParse::default();
    for entrada in crudo.anchors {
        // Sin el propósito de correo no se ofrece: no es un error, es la guarda.
        if !has_email_purpose(&entrada.trust_bits) {
            continue;
        }
        match pem_to_der(&entrada.certificate_pem) {
            Ok(der) => {
                let fingerprint = fingerprint_hex(&der);
                salida.anchors.push(CuratedAnchor {
                    owner: entrada.owner,
                    display_name: entrada.display_name,
                    not_after: entrada.not_after,
                    fingerprint,
                    der,
                });
            }
            Err(reason) => salida.skipped.push(SkippedAnchor {
                display_name: entrada.display_name,
                reason,
            }),
        }
    }
    Ok(salida)
}

/// Reconcilia la lista curada con las anclas que la cuenta tiene confiadas y
/// devuelve lo que ve la ventana, en orden: **primero** el catálogo (cada una con
/// `trusted` según si su huella está entre las de la cuenta), **después** las
/// anclas de la cuenta que no están en el catálogo (las «propias», siempre
/// confiadas: están porque la persona las agregó).
pub fn reconcile(catalog: &[CuratedAnchor], account: &[AccountAnchor]) -> Vec<AnchorView> {
    use std::collections::HashSet;

    let confiadas: HashSet<&str> = account.iter().map(|a| a.fingerprint.as_str()).collect();
    let en_catalogo: HashSet<&str> = catalog.iter().map(|a| a.fingerprint.as_str()).collect();

    let mut vista: Vec<AnchorView> = catalog
        .iter()
        .map(|a| AnchorView {
            fingerprint: a.fingerprint.clone(),
            owner: a.owner.clone(),
            display_name: a.display_name.clone(),
            not_after: a.not_after.clone(),
            trusted: confiadas.contains(a.fingerprint.as_str()),
            from_catalog: true,
        })
        .collect();

    for propia in account {
        if en_catalogo.contains(propia.fingerprint.as_str()) {
            continue;
        }
        vista.push(AnchorView {
            fingerprint: propia.fingerprint.clone(),
            owner: String::new(),
            display_name: propia.subject.clone(),
            not_after: propia.not_after.clone(),
            trusted: true,
            from_catalog: false,
        });
    }
    vista
}

#[cfg(test)]
mod tests {
    use super::*;

    // Certificados de juguete (EC P-256, autofirmados, generados con openssl para
    // estas pruebas; no son raíces reales). Cada PEM es el que sale de
    // `openssl x509`, y su DER en base64 de una sola línea se usa para comparar.
    const PEM_A: &str = "-----BEGIN CERTIFICATE-----
MIIBbDCCARKgAwIBAgIUOk8s+Izmjvlkmv3WGUuMzIrYjPIwCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwRUmFpeiBkZSBqdWd1ZXRlIGEwHhcNMjYxMjIzMDAwODMxWhcN
MzYxMjIwMDAwODMxWjAcMRowGAYDVQQDDBFSYWl6IGRlIGp1Z3VldGUgYTBZMBMG
ByqGSM49AgEGCCqGSM49AwEHA0IABIDSW8QtcuRVMrZPyw+sof6yiuyDPe3GQC+S
t1AYE9ieCmPOwjiNR5lOUe9ZCQeKezzw5VsDXYz4U6hiLyBl3YujMjAwMB0GA1Ud
DgQWBBQkBcaHoQf1/IuUS5CjwpiBo53v7DAPBgNVHRMBAf8EBTADAQH/MAoGCCqG
SM49BAMCA0gAMEUCIQDsBq1C2vXy/4gc4LMGDwbbCvyRxLiNicEUKXSIf2V0dgIg
Dmv3Hw3oQty3TUBvkp+PNV3+CmkSjMo7N2/NtF+9u3A=
-----END CERTIFICATE-----
";
    const DER_A_B64: &str = "MIIBbDCCARKgAwIBAgIUOk8s+Izmjvlkmv3WGUuMzIrYjPIwCgYIKoZIzj0EAwIwHDEaMBgGA1UEAwwRUmFpeiBkZSBqdWd1ZXRlIGEwHhcNMjYxMjIzMDAwODMxWhcNMzYxMjIwMDAwODMxWjAcMRowGAYDVQQDDBFSYWl6IGRlIGp1Z3VldGUgYTBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABIDSW8QtcuRVMrZPyw+sof6yiuyDPe3GQC+St1AYE9ieCmPOwjiNR5lOUe9ZCQeKezzw5VsDXYz4U6hiLyBl3YujMjAwMB0GA1UdDgQWBBQkBcaHoQf1/IuUS5CjwpiBo53v7DAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0gAMEUCIQDsBq1C2vXy/4gc4LMGDwbbCvyRxLiNicEUKXSIf2V0dgIgDmv3Hw3oQty3TUBvkp+PNV3+CmkSjMo7N2/NtF+9u3A=";
    /// `sha256sum a.der` del certificado A, calculado fuera de este código.
    const SHA_A: &str = "3e6438230a12cf76b302d7cfe87312015dcd39ed48c4934f3483ec9cdfeac8d3";

    const PEM_B: &str = "-----BEGIN CERTIFICATE-----
MIIBbTCCARKgAwIBAgIUH7F6JBZINVq+eP5Z/lW7oy7veMUwCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwRUmFpeiBkZSBqdWd1ZXRlIGIwHhcNMjYxMjIzMDAwODMxWhcN
MzYxMjIwMDAwODMxWjAcMRowGAYDVQQDDBFSYWl6IGRlIGp1Z3VldGUgYjBZMBMG
ByqGSM49AgEGCCqGSM49AwEHA0IABA9TuAZf+zij4xSDpb3CkyR0xx7A2KGp4DU3
a45tOcK19n577q6sWkbZD54j+aERYpDtwietVxM7YYZJhRlUElWjMjAwMB0GA1Ud
DgQWBBSCAnYoL5FA0cuuKqRo2blZmRjibzAPBgNVHRMBAf8EBTADAQH/MAoGCCqG
SM49BAMCA0kAMEYCIQC7f9pOqLrihNQkS8Ua261NcIVTnM+VqXD1WUgO0TAXbAIh
AOu4d5nfJZBb7GFDMO2ZfDDn4Oj0oqXwrsx9GUHX7YMl
-----END CERTIFICATE-----
";
    const SHA_B: &str = "8d9266d657b7f736e60b2ee461e73c20d9fdff6e89a13955167a22418df06216";

    fn der_a() -> Vec<u8> {
        base64::engine::general_purpose::STANDARD
            .decode(DER_A_B64)
            .unwrap()
    }

    fn json_catalogo(entradas: &[(&str, &[&str], &str)]) -> String {
        let items: Vec<String> = entradas
            .iter()
            .map(|(nombre, bits, pem)| {
                serde_json::json!({
                    "owner": "Dueña de juguete",
                    "display_name": nombre,
                    "trust_bits": bits,
                    "not_after": "2036-12-20T00:08:31Z",
                    "certificate_pem": pem,
                })
                .to_string()
            })
            .collect();
        format!("{{\"anchors\":[{}]}}", items.join(","))
    }

    fn curada(nombre: &str, huella: &str) -> CuratedAnchor {
        CuratedAnchor {
            owner: "Dueña".into(),
            display_name: nombre.into(),
            not_after: "2036-12-20T00:08:31Z".into(),
            fingerprint: huella.into(),
            der: vec![1, 2, 3],
        }
    }

    fn de_cuenta(huella: &str, subject: &str) -> AccountAnchor {
        AccountAnchor {
            fingerprint: huella.into(),
            subject: subject.into(),
            not_after: "2030-01-01T00:00:00Z".into(),
        }
    }

    // --- fingerprint_hex ---

    #[test]
    fn la_huella_es_el_sha256_del_der_en_hexadecimal_minuscula() {
        assert_eq!(fingerprint_hex(&der_a()), SHA_A);
        assert_eq!(fingerprint_hex(&der_a()), fingerprint_hex(&der_a()));
        assert_eq!(
            fingerprint_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    // --- pem_to_der ---

    #[test]
    fn un_pem_valido_da_el_der_esperado() {
        assert_eq!(pem_to_der(PEM_A).unwrap(), der_a());
    }

    #[test]
    fn el_pem_tolera_espacios_y_texto_alrededor_de_las_guardas() {
        let con_ruido = format!("# comentario\n\n{PEM_A}\n  \n");
        assert_eq!(pem_to_der(&con_ruido).unwrap(), der_a());
    }

    #[test]
    fn un_pem_sin_guarda_begin_es_error() {
        let sin_begin = PEM_A.replace("-----BEGIN CERTIFICATE-----", "");
        assert!(pem_to_der(&sin_begin).unwrap_err().contains("BEGIN"));
    }

    #[test]
    fn un_pem_sin_guarda_end_es_error() {
        let sin_end = PEM_A.replace("-----END CERTIFICATE-----", "");
        assert!(pem_to_der(&sin_end).unwrap_err().contains("END"));
    }

    #[test]
    fn un_pem_con_dos_bloques_es_error() {
        let doble = format!("{PEM_A}{PEM_B}");
        assert!(pem_to_der(&doble).unwrap_err().contains("más de un bloque"));
    }

    #[test]
    fn un_pem_con_el_cuerpo_vacio_es_error() {
        let vacio = "-----BEGIN CERTIFICATE-----\n  \n-----END CERTIFICATE-----\n";
        assert!(pem_to_der(vacio).unwrap_err().contains("vacío"));
    }

    #[test]
    fn un_pem_con_base64_invalido_es_error() {
        let roto = "-----BEGIN CERTIFICATE-----\n!!!no es base64!!!\n-----END CERTIFICATE-----\n";
        assert!(pem_to_der(roto).unwrap_err().contains("base64"));
    }

    // --- any_to_der ---

    #[test]
    fn un_pem_importado_se_desenvuelve_al_mismo_der() {
        assert_eq!(
            any_to_der(PEM_A.as_bytes()).unwrap(),
            pem_to_der(PEM_A).unwrap()
        );
    }

    #[test]
    fn un_der_crudo_no_utf8_viaja_tal_cual() {
        let crudo = der_a();
        assert!(std::str::from_utf8(&crudo).is_err());
        assert_eq!(any_to_der(&crudo).unwrap(), crudo);
    }

    #[test]
    fn un_texto_sin_guardas_pem_viaja_tal_cual() {
        let texto = b"esto no es un certificado, lo juzga el almacen";
        assert_eq!(any_to_der(texto).unwrap(), texto.to_vec());
    }

    #[test]
    fn un_pem_roto_importado_es_error_y_no_se_manda_como_der() {
        let roto = "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n";
        assert!(any_to_der(roto.as_bytes()).is_err());
    }

    // --- parse_catalog ---

    #[test]
    fn el_catalogo_se_queda_con_las_anclas_de_correo_en_cualquier_grafia() {
        for bit in ["email", "S/MIME", "smime", " Email ", "EMAIL", "s/mime"] {
            let json = json_catalogo(&[("Con correo", &[bit], PEM_A)]);
            let r = parse_catalog(&json).unwrap();
            assert_eq!(
                r.anchors.len(),
                1,
                "el bit {bit:?} debe habilitar el correo"
            );
            assert!(r.skipped.is_empty());
        }
    }

    #[test]
    fn el_catalogo_descarta_sin_ruido_las_raices_que_no_son_de_correo() {
        // SEGURIDAD: una raíz web-PKI/TLS no se ofrece nunca como ancla S/MIME.
        for bits in [
            vec![],
            vec!["websites"],
            vec!["code_signing", "tls"],
            vec!["smimeX"],
        ] {
            let json = json_catalogo(&[("Solo web", &bits, PEM_A)]);
            let r = parse_catalog(&json).unwrap();
            assert!(r.anchors.is_empty(), "los bits {bits:?} no son de correo");
            assert!(
                r.skipped.is_empty(),
                "una no-correo se filtra, no se reporta"
            );
        }
    }

    #[test]
    fn el_catalogo_mezclado_separa_buenas_rotas_y_ajenas() {
        let json = json_catalogo(&[
            ("Buena A", &["email"], PEM_A),
            ("Solo web", &["websites"], PEM_B),
            (
                "Correo roto",
                &["S/MIME"],
                "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----",
            ),
            ("Buena B", &["websites", "smime"], PEM_B),
        ]);
        let r = parse_catalog(&json).unwrap();

        let nombres: Vec<&str> = r.anchors.iter().map(|a| a.display_name.as_str()).collect();
        assert_eq!(nombres, ["Buena A", "Buena B"]);
        assert_eq!(r.anchors[0].fingerprint, SHA_A);
        assert_eq!(r.anchors[0].der, der_a());
        assert_eq!(r.anchors[1].fingerprint, SHA_B);

        assert_eq!(r.skipped.len(), 1);
        assert_eq!(r.skipped[0].display_name, "Correo roto");
        assert!(!r.skipped[0].reason.is_empty());
    }

    #[test]
    fn un_catalogo_que_no_es_json_es_error() {
        assert!(parse_catalog("no es json").unwrap_err().contains("JSON"));
    }

    #[test]
    fn el_catalogo_embebido_parsea_sin_entradas_descartadas() {
        // Cuida contra un error de autoría al poblarlo: una entrada de correo con
        // el PEM ilegible no puede llegar a la aplicación.
        let r = parse_catalog(CATALOG_JSON).expect("el catálogo embebido debe ser JSON válido");
        assert!(
            r.skipped.is_empty(),
            "entradas descartadas: {:?}",
            r.skipped
        );
    }

    #[test]
    fn el_catalogo_cacheado_coincide_con_el_embebido() {
        let esperado = parse_catalog(CATALOG_JSON).unwrap().anchors;
        assert_eq!(catalog(), esperado.as_slice());
        // Cacheado de verdad: las llamadas devuelven la misma porción, no una
        // copia nueva. No se exige que esté vacío: poblarlo es un paso de
        // empaquetado y no debe romper esta prueba.
        assert!(std::ptr::eq(catalog(), catalog()));
    }

    // --- reconcile ---

    #[test]
    fn la_ancla_del_catalogo_esta_confiada_si_su_huella_esta_en_la_cuenta() {
        let catalogo = [curada("Uno", "aa"), curada("Dos", "bb")];
        let cuenta = [de_cuenta("bb", "CN=Dos")];

        let vista = reconcile(&catalogo, &cuenta);

        assert_eq!(vista.len(), 2);
        assert_eq!(vista[0].fingerprint, "aa");
        assert!(!vista[0].trusted);
        assert_eq!(vista[1].fingerprint, "bb");
        assert!(vista[1].trusted);
        assert!(vista.iter().all(|v| v.from_catalog));
        // El nombre mostrado es el del catálogo, no el subject de la cuenta.
        assert_eq!(vista[1].display_name, "Dos");
    }

    #[test]
    fn la_ancla_propia_de_la_cuenta_va_al_final_confiada_y_sin_catalogo() {
        let catalogo = [curada("Uno", "aa"), curada("Dos", "bb")];
        let cuenta = [
            de_cuenta("zz", "CN=Mi organización"),
            de_cuenta("aa", "CN=Uno"),
        ];

        let vista = reconcile(&catalogo, &cuenta);

        let huellas: Vec<&str> = vista.iter().map(|v| v.fingerprint.as_str()).collect();
        assert_eq!(huellas, ["aa", "bb", "zz"]);
        let propia = &vista[2];
        assert!(!propia.from_catalog);
        assert!(propia.trusted);
        assert_eq!(propia.display_name, "CN=Mi organización");
        assert_eq!(propia.owner, "");
        assert_eq!(propia.not_after, "2030-01-01T00:00:00Z");
        // La que está en ambos no se duplica.
        assert_eq!(vista.iter().filter(|v| v.fingerprint == "aa").count(), 1);
    }

    #[test]
    fn sin_catalogo_ni_cuenta_no_hay_nada_que_mostrar() {
        assert!(reconcile(&[], &[]).is_empty());
    }

    #[test]
    fn con_la_cuenta_vacia_ninguna_ancla_del_catalogo_esta_confiada() {
        let vista = reconcile(&[curada("Uno", "aa")], &[]);
        assert!(!vista[0].trusted);
    }
}
