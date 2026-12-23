//! El correo, tal como lo entrega `vasak-accounts-sync`.
//!
//! ── Esta aplicación no habla IMAP ───────────────────────────────────────────
//!
//! Y no es una etapa pendiente: es lo que hace que sea segura de tener abierta.
//!
//! El correo lo lee el sincronizador, que corre como servicio del usuario y ya
//! tiene la conexión abierta esperando avisos del servidor. Esta ventana le pide
//! la lista y el texto por el bus de sesión. Con eso:
//!
//! - **Nunca toca una credencial.** No pide `account.email`, no ve una
//!   contraseña, no manda un `LOGIN`. Un `vasak-mail` reemplazado no llega a la
//!   casilla de nadie: no tiene con qué.
//! - No abre una segunda conexión contra el servidor de la persona. Hay
//!   servidores que cuentan las conexiones y cortan.
//! - El mensaje ya viene interpretado. El parser de MIME —que es lo que muerde
//!   lo que escribió un desconocido— vive del otro lado, en un proceso que no
//!   dibuja nada.
//!
//! Lo que llega acá igual **es texto que escribió cualquiera**: se muestra, no se
//! interpreta. Nada de esto se convierte en HTML ni se ejecuta.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri_plugin_vsk_store::{Error as StoreError, StoreClient, Verified};

use crate::anclas::{self, AccountAnchor, AnchorView};

const SERVICIO: &str = "ar.net.vasak.os.AccountsSync";
const RUTA: &str = "/ar/net/vasak/os/AccountsSync";
const INTERFAZ: &str = "ar.net.vasak.os.AccountsSync";

/// Una cuenta con correo, y cuánto tiene sin leer.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Cuenta {
    pub account_id: String,
    pub display_name: String,
    #[serde(default)]
    pub sin_leer: u32,
    /// Vacío si la cuenta anda. Si no, qué pasó — hay que poder decir «no se
    /// pudo» y no un cero que parece «no tenés correo».
    #[serde(default)]
    pub error: String,
}

/// Un archivo pegado a un mensaje.
///
/// El nombre viene **ya saneado** del sincronizador: sin separadores de ruta,
/// sin `..` y sin caracteres de control. Lo eligió quien mandó el mensaje, así
/// que se propone y no se obedece — el destino lo elige la persona.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Adjunto {
    /// El número de parte en el árbol MIME, para pedirla al servidor.
    pub parte: String,
    pub nombre: String,
    pub tipo: String,
}

/// Una carpeta del servidor.
///
/// `uso` es para qué sirve —`entrada`, `enviados`, `papelera`…— y lo calcula el
/// sincronizador, que es quien habla IMAP: sale de `SPECIAL-USE` cuando el
/// servidor lo anuncia y de comparar nombres conocidos cuando no.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Casilla {
    /// El nombre que se le manda al servidor.
    pub ruta: String,
    /// El nombre que se muestra, ya decodificado.
    pub nombre: String,
    pub uso: String,
    /// Si se puede abrir. Las que no, existen sólo como rama de la jerarquía.
    pub seleccionable: bool,
}

/// Un mensaje en la lista, sin su cuerpo.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Resumen {
    pub uid: u32,
    /// Cómo se firma quien lo mandó.
    pub de: String,
    /// Su dirección de verdad, aparte del nombre.
    ///
    /// **Las dos cosas se muestran.** Un remitente que se pone de nombre
    /// «soporte@banco.com» y escribe desde otra dirección es el fraude más común
    /// que hay; mostrar sólo el nombre es lo que lo hace funcionar.
    pub direccion: String,
    pub asunto: String,
    /// ISO 8601. Vacío si la fecha del mensaje no se entendió.
    pub fecha: String,
    pub sin_leer: bool,
    pub con_adjuntos: bool,
    /// El número del mensaje en el almacén del sistema, si salió de ahí. Es lo
    /// que permite abrirlo sin ir al servidor; `None` si la lista vino en vivo.
    #[serde(default)]
    pub store_id: Option<i64>,
}

/// El HTML de un mensaje, **ya saneado** por el sincronizador.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Sanitized {
    pub html: String,
    #[serde(default)]
    pub imagenes_bloqueadas: u32,
    #[serde(default)]
    pub recortado: bool,
}

/// Cómo quedó un mensaje cifrado después de intentar abrirlo al bajarlo.
///
/// `Other` existe para que un valor que el servicio agregue mañana no rompa la
/// apertura de **todos** los mensajes: serde falla la fila entera con una
/// variante desconocida. La ventana lo trata como «no se pudo abrir», que es lo
/// conservador: no afirma que se abrió algo que no sabemos qué es.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Encryption {
    Opened,
    Unavailable,
    #[serde(other)]
    Other,
}

/// El estado S/MIME de un mensaje, tal como lo guarda el servicio. `None` en
/// `Abierto` quiere decir que no venía ni firmado ni cifrado.
///
/// `valid` es el resultado de la validación de confianza X.509 del servicio
/// (vasak-accounts#191): `true` sólo cuando la firma cerró **y** su certificado
/// encadena hasta una ancla de confianza configurada en la cuenta. La ventana lo
/// lee para mostrar el veredicto de confianza (vasak-mail#109), con `=== true`
/// estricto y únicamente junto a un firmante.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SmimeStatus {
    #[serde(default)]
    pub valid: bool,
    /// El firmante, sólo cuando la firma cerró y liga al `From`.
    #[serde(default)]
    pub signer: Option<String>,
    #[serde(default)]
    pub encryption: Option<Encryption>,
}

/// El estado OpenPGP de un mensaje, tal como lo guarda el servicio. `None` en
/// `Abierto` quiere decir que no venía ni firmado ni cifrado con PGP.
///
/// `signature` va como texto (`known`, `unknown`, `unverifiable`): un valor
/// nuevo del servicio no rompe la apertura, y la ventana lo lee como «no
/// verificable». `signer` es la huella, sólo con firma conocida.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PgpStatus {
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub signer: Option<String>,
    #[serde(default)]
    pub encryption: Option<Encryption>,
}

/// El resultado de un método de autenticación del remitente (RFC 8601), como lo
/// informó el servidor de la persona. Va como texto, igual que la firma PGP: un
/// valor que el servicio agregue mañana cae en `Other` y la ventana lo lee como
/// «no concluyente», sin romper la apertura del mensaje.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthResult {
    Pass,
    Fail,
    Softfail,
    Neutral,
    None,
    Temperror,
    Permerror,
    #[serde(other)]
    Other,
}

/// La autenticación del remitente (SPF/DKIM/DMARC) que estampó el servidor de la
/// persona en `Authentication-Results`. `None` en `Abierto` quiere decir que no
/// había cabecera de confianza; un campo en `None` quiere decir que ese método no
/// estaba. Sólo lo trae el almacén: la lectura en vivo no lo tiene.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct AuthResults {
    /// El `authserv-id` con el que se identifica el servidor que estampó esta
    /// cabecera (p. ej. `mx.google.com`), tal como vino: recortado, **sin** pasar
    /// a minúsculas. Lo conserva el sincronizador (vasak-mail#101). `None` si no
    /// había uno legible. Es lo que la ventana coteja contra el `authserv-id` de
    /// confianza de la cuenta ([`Abierto::trusted_authserv_id`]) para decidir si
    /// la cabecera es de veras del servidor de la persona: sin esa coincidencia
    /// un `pass` no puede afirmarse como «autenticado». Ver `tools/autenticacion.ts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authserv_id: Option<String>,
    #[serde(default)]
    pub spf: Option<AuthResult>,
    #[serde(default)]
    pub dkim: Option<AuthResult>,
    #[serde(default)]
    pub dmarc: Option<AuthResult>,
}

/// Un mensaje abierto.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Abierto {
    pub texto: String,
    /// El mensaje era más largo de lo que se trae. Se dice: un texto que termina
    /// a la mitad sin explicación parece un mensaje roto.
    pub recortado: bool,
    /// Los archivos pegados: cuáles hay, cómo se llaman y qué número de parte
    /// tienen. Era un booleano —«trae algo»— y ahora es la lista.
    ///
    /// Se nombran aunque **todavía no se puedan abrir**: quien lee un mensaje y
    /// no se entera de que traía un archivo, lo pierde. Saber cuál es perderlo
    /// más despacio, pero el nombre es lo que después deja ir a buscarlo.
    ///
    /// **Si `recortado` es cierto, esta lista puede estar corta.** Se arma
    /// mirando lo que se trajo, y lo que se trae tiene tope: un adjunto que
    /// quedó más allá del corte no aparece. Lo cubre el aviso de que el mensaje
    /// está recortado, que la ventana ya tiene que dar igual.
    pub adjuntos: Vec<Adjunto>,
    /// El mismo mensaje con su formato, ya saneado, o `None` si no traía HTML.
    ///
    /// Faltaba en este tipo, y como lo que no está en el tipo se descarta al
    /// leer la respuesta, el HTML que mandaba el servicio nunca llegaba a la
    /// ventana: la vista con formato no aparecía nunca.
    #[serde(default)]
    pub con_formato: Option<Sanitized>,
    /// El identificador del mensaje, para enganchar la respuesta a la
    /// conversación. Vacío si el mensaje no traía uno, que pasa.
    #[serde(default)]
    pub message_id: String,
    #[serde(default)]
    pub referencias: Vec<String>,
    /// A dónde va la respuesta: el `Reply-To` si lo hay, y el remitente si no.
    #[serde(default)]
    pub responder_a: String,
    #[serde(default)]
    pub nombre: String,
    /// Si venía firmado o cifrado. Sólo lo trae el almacén: la lectura en vivo
    /// no descifra ni verifica, y ahí queda `None`.
    #[serde(default)]
    pub smime: Option<SmimeStatus>,
    /// Lo mismo para OpenPGP.
    #[serde(default)]
    pub pgp: Option<PgpStatus>,
    /// La autenticación del remitente (SPF/DKIM/DMARC) informada por el servidor.
    /// Sólo del almacén, como la firma.
    #[serde(default)]
    pub authentication: Option<AuthResults>,
    /// El `authserv-id` de **confianza** de la cuenta: el nombre con el que se
    /// identifica el servidor de entrada de esta cuenta (`GetTrustedAuthservId`
    /// del almacén). Vacío si la cuenta no lo tiene configurado —y entonces no se
    /// puede afirmar «autenticado» (fail-safe)— o si no hubo un `authserv-id`
    /// observado que cotejar. La ventana lo compara, ASCII sin distinguir
    /// mayúsculas, contra `authentication.authserv_id`. Ver `tools/autenticacion.ts`.
    #[serde(default)]
    pub trusted_authserv_id: String,
}

/// Cuántos mensajes se piden del almacén por casilla: los mismos que mostraba
/// la lista en vivo.
const STORE_PAGE: u32 = 200;

/// El cliente del almacén de `tauri-plugin-vsk-store`, que comprueba que el
/// dueño del nombre del sincronizador sea el de verdad antes de creerle nada.
/// Se guarda una vez al arrancar ([`use_store`]).
static STORE: std::sync::OnceLock<Arc<StoreClient>> = std::sync::OnceLock::new();

/// Guarda el cliente del plugin. Lo llama `lib.rs` al arrancar.
pub fn use_store(client: Arc<StoreClient>) {
    let _ = STORE.set(client);
}

fn store() -> Result<Arc<StoreClient>, String> {
    STORE
        .get()
        .cloned()
        .ok_or_else(|| "el cliente del almacén todavía no está listo".to_string())
}

/// El mensaje de un error del plugin, con el nombre del error de D-Bus cuando
/// lo hay.
fn describe(metodo: &str, error: &StoreError) -> String {
    match error {
        StoreError::Store {
            name: Some(name), ..
        } => format!("{metodo}: {name}: {error}"),
        other => format!("{metodo}: {other}"),
    }
}

/// Lo que devuelve [`mensajes`] cuando la persona le dijo que no al almacén.
///
/// **No se traduce**: es una marca que mira la ventana para pintar el estado de
/// «sin permiso» con su botón, y el texto lo pone ella en el idioma de la sesión
/// (`src/tools/store-permission.ts`). Una frase traducida acá saldría en el
/// idioma con el que se compiló el programa, no en el de quien mira.
pub(crate) const STORE_PERMISSION_DENIED: &str = "store-permission-denied";

/// Si el error de una lectura del almacén es el «no» de la persona al permiso.
///
/// Es `org.freedesktop.DBus.Error.AccessDenied` —el único que
/// `vasak-permissions` le devuelve al almacén cuando la decisión guardada es
/// «no»— tal como lo deja [`describe`]. Se distingue a propósito del
/// **fail-closed del chequeo de dueño**: cuando el nombre del sincronizador lo
/// tiene un impostor, o no lo tiene nadie, el plugin devuelve
/// [`StoreError::Impostor`] / [`StoreError::NotRunning`] —motivo «no disponible»,
/// nunca «denegado»—, y ésos **no** son un «sin permiso»: ahí la ventana va al
/// servidor, no muestra el botón de volver a pedir. Mismo criterio que
/// `StoreError::is_denied`.
pub(crate) fn denied_by_store(error: &str) -> bool {
    error.contains("org.freedesktop.DBus.Error.AccessDenied")
}

/// Llama a la interfaz en vivo del sincronizador —abrir, marcar, **mandar
/// correo**—, por el dueño comprobado: mandarle un correo a un impostor sería
/// peor que leerle datos inventados.
async fn llamar<A>(metodo: &str, argumentos: &A) -> Result<String, String>
where
    A: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    store()?
        .call_on(RUTA, INTERFAZ, metodo, argumentos)
        .await
        .map_err(|e| describe(metodo, &e))
}

/// Lo mismo, para los métodos que no contestan nada.
async fn llamar_sin_respuesta<A>(metodo: &str, argumentos: &A) -> Result<(), String>
where
    A: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    store()?
        .call_on::<_, ()>(RUTA, INTERFAZ, metodo, argumentos)
        .await
        .map_err(|e| describe(metodo, &e))
}

/// Llama a un método del almacén.
///
/// **Sin tope de tiempo** a propósito: la primera lectura puede abrir el
/// diálogo de permiso de `vasak-permissions`, y la respuesta llega cuando la
/// persona lo cierra.
async fn call_store<A>(metodo: &str, argumentos: &A) -> Result<String, String>
where
    A: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    store()?
        .call_json(metodo, argumentos)
        .await
        .map_err(|e| describe(metodo, &e))
}

/// El `authserv-id` de **confianza** de una cuenta, o cadena vacía si no tiene
/// ninguno configurado (`GetTrustedAuthservId` del almacén, vasak-mail#101). Va
/// por el mismo cliente comprobado que el resto del almacén: preguntarle a un
/// impostor cuál es el servidor de confianza de la cuenta forzaría coincidencias
/// falsas, así que esta respuesta tiene que venir del dueño de verdad.
///
/// Cualquier error —el servicio no está, el método todavía no existe, la cuenta
/// no se encontró— también cae en vacío: sin un valor de confianza no se puede
/// afirmar «autenticado» (fail-safe), y un problema para leerlo no debe trabar la
/// apertura del mensaje.
///
/// Y **tampoco debe trabarla una respuesta que no llega**: `call_store` no tiene
/// tope de tiempo a propósito (la primera lectura puede abrir el diálogo de
/// permiso de `vasak-permissions`), pero este dato es opcional —decide un
/// distintivo— y se pide sobre un mensaje que ya está en la mano, con el permiso
/// del almacén ya resuelto al traerlo. Si el almacén no responde, se acota la
/// espera y se abre el mensaje sin el distintivo: `unwrap_or_default` atrapa un
/// error, no una llamada colgada, así que el tope de tiempo es lo que cierra el
/// fail-safe.
const TRUSTED_AUTHSERV_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

async fn trusted_authserv_id(account_id: &str) -> String {
    leer_opcional_con_tope(
        TRUSTED_AUTHSERV_DEADLINE,
        call_store("GetTrustedAuthservId", &(account_id,)),
    )
    .await
}

/// Acota una lectura **opcional** del almacén a `deadline` y la reduce a texto:
/// la respuesta si llega a tiempo, cadena vacía si falla **o si no llega**. El
/// tope de tiempo es la pieza que cierra el fail-safe —`unwrap_or_default` atrapa
/// un error, no una llamada colgada—; está separada de la llamada para poder
/// probarla con un futuro cualquiera, sin levantar un bus.
async fn leer_opcional_con_tope<F>(deadline: std::time::Duration, lectura: F) -> String
where
    F: std::future::Future<Output = Result<String, String>>,
{
    match tokio::time::timeout(deadline, lectura).await {
        Ok(respuesta) => respuesta.unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Una casilla tal como la guarda el almacén.
#[derive(Debug, Clone, Deserialize)]
struct StoredMailbox {
    id: i64,
    name: String,
    display_name: String,
    role: String,
}

/// Un mensaje de la lista del almacén.
#[derive(Debug, Clone, Deserialize)]
struct StoredSummary {
    id: i64,
    uid: u64,
    from_addr: String,
    subject: String,
    date_ts: i64,
    flags_seen: bool,
    has_attachments: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct StoredPage {
    items: Vec<StoredSummary>,
}

/// Un adjunto como lo guarda el almacén.
#[derive(Debug, Clone, Deserialize)]
struct StoredAttachment {
    part_number: String,
    #[serde(default)]
    name: Option<String>,
    content_type: String,
}

/// Un mensaje entero del almacén.
#[derive(Debug, Clone, Deserialize)]
struct StoredMessage {
    /// De qué casilla y con qué UID: el número del almacén se reusa cuando la
    /// ventana de sincronización corre, así que hay que comprobar que es el
    /// mensaje que se pidió.
    #[serde(default)]
    uid: u64,
    #[serde(default)]
    mailbox_name: String,
    #[serde(default)]
    message_id: Option<String>,
    from_addr: String,
    #[serde(default)]
    reply_to: Option<String>,
    #[serde(default)]
    text_body: Option<String>,
    #[serde(default)]
    html_body: Option<String>,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    smime: Option<SmimeStatus>,
    #[serde(default)]
    pgp: Option<PgpStatus>,
    #[serde(default)]
    authentication: Option<AuthResults>,
    #[serde(default)]
    attachments: Vec<StoredAttachment>,
}

/// Si lo que contestó el almacén es el mensaje que se pidió: misma casilla y
/// mismo UID. La de entrada se compara sin mayúsculas, como la pide IMAP.
fn is_requested(m: &StoredMessage, casilla: &str, uid: u32) -> bool {
    m.uid == u64::from(uid)
        && (m.mailbox_name == casilla
            || (casilla.eq_ignore_ascii_case("INBOX")
                && m.mailbox_name.eq_ignore_ascii_case("INBOX")))
}

/// Cuántas imágenes remotas bloqueó el saneador del servicio: cada una dejó su
/// dirección en `data-vsk-src` (`REMOTE_SRC_ATTRIBUTE` de `html.rs`).
fn blocked_images(html: &str) -> u32 {
    u32::try_from(html.matches("data-vsk-src=").count()).unwrap_or(u32::MAX)
}

/// El uso de una casilla, en las palabras de la ventana, a partir del rol que
/// guarda el almacén.
pub fn usage_for_role(rol: &str) -> &'static str {
    match rol {
        "inbox" => "entrada",
        "sent" => "enviados",
        "drafts" => "borradores",
        "trash" => "papelera",
        "junk" => "spam",
        "archive" => "archivo",
        _ => "ninguno",
    }
}

/// Separa `Nombre <dirección>` en sus dos partes, como las muestra la lista:
/// el nombre **y** la dirección, nunca sólo el nombre.
pub fn split_sender(texto: &str) -> (String, String) {
    let texto = texto.trim();
    if let (Some(abre), true) = (texto.rfind('<'), texto.ends_with('>')) {
        let nombre = texto[..abre].trim().trim_matches('"').trim().to_string();
        let direccion = texto[abre + 1..texto.len() - 1].trim().to_string();
        let nombre = if nombre.is_empty() {
            direccion.clone()
        } else {
            nombre
        };
        return (nombre, direccion);
    }
    (texto.to_string(), texto.to_string())
}

/// La fecha en ISO 8601, o vacía si el almacén no la entendió (`0`).
pub fn iso_date(segundos: i64) -> String {
    if segundos <= 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(segundos, 0)
        .map(|f| f.to_rfc3339())
        .unwrap_or_default()
}

/// Busca en lo guardado la casilla que la ventana pide por su ruta. La de
/// entrada se compara sin mayúsculas: el estándar dice que `INBOX` se escribe
/// como se quiera.
fn find_stored_mailbox<'a>(
    guardadas: &'a [StoredMailbox],
    ruta: &str,
) -> Option<&'a StoredMailbox> {
    guardadas.iter().find(|c| {
        c.name == ruta
            || (ruta.eq_ignore_ascii_case("INBOX") && c.name.eq_ignore_ascii_case("INBOX"))
    })
}

async fn stored_mailboxes(account_id: &str) -> Result<Vec<StoredMailbox>, String> {
    let json = call_store("ListMailboxes", &(account_id,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudieron leer las carpetas: {e}"))
}

/// Lo que el almacén tenía para una casilla. Partido en tres porque las tres
/// respuestas llevan a la ventana a lugares distintos.
enum StoredMessages {
    /// El almacén los tiene —vacío incluido—: es lo que se muestra.
    Hit(Vec<Resumen>),
    /// El almacén no los tiene todavía —el área no se encendió, la primera
    /// vuelta no terminó, el llavero está bloqueado, el servicio no está—: la
    /// ventana va al servidor.
    Miss,
    /// La persona le dijo que no al almacén: la ventana muestra «sin permiso»
    /// con el botón para volver a pedirlo, sin ir al servidor por detrás.
    Denied,
}

/// Los mensajes de una casilla, **del almacén**.
///
/// [`StoredMessages::Miss`] cuando el almacén no los tiene y hay que ir al
/// servidor; [`StoredMessages::Denied`] cuando el «no» al permiso es lo que
/// lo impide ([`denied_by_store`]), que no es lo mismo: ahí no se va al
/// servidor, se ofrece volver a pedir el permiso.
async fn stored_messages(account_id: &str, casilla: &str) -> StoredMessages {
    let guardadas = match stored_mailboxes(account_id).await {
        Ok(guardadas) => guardadas,
        Err(e) if denied_by_store(&e) => return StoredMessages::Denied,
        Err(_) => return StoredMessages::Miss,
    };
    let Some(id) = find_stored_mailbox(&guardadas, casilla).map(|c| c.id) else {
        return StoredMessages::Miss;
    };
    match call_store("ListMessages", &(account_id, id, "", STORE_PAGE)).await {
        Ok(json) => match summaries_from_page(&json) {
            Some(lista) => StoredMessages::Hit(lista),
            None => StoredMessages::Miss,
        },
        Err(e) if denied_by_store(&e) => StoredMessages::Denied,
        Err(_) => StoredMessages::Miss,
    }
}

/// La lista de una página de `ListMessages`. Vacía también vale: la casilla
/// está en el almacén y no tiene nada, e ir al servidor cada vez que se abre
/// una carpeta vacía sería justo lo que el almacén viene a evitar. `None`
/// sólo si la respuesta no se entiende.
fn summaries_from_page(json: &str) -> Option<Vec<Resumen>> {
    let pagina: StoredPage = serde_json::from_str(json).ok()?;
    Some(
        pagina
            .items
            .into_iter()
            .filter_map(summary_from_store)
            .collect(),
    )
}

/// Un resumen de la lista a partir de uno del almacén.
fn summary_from_store(m: StoredSummary) -> Option<Resumen> {
    let (de, direccion) = split_sender(&m.from_addr);
    Some(Resumen {
        uid: u32::try_from(m.uid).ok()?,
        de,
        direccion,
        asunto: m.subject,
        fecha: iso_date(m.date_ts),
        sin_leer: !m.flags_seen,
        con_adjuntos: m.has_attachments,
        store_id: Some(m.id),
    })
}

/// Un mensaje abierto a partir de uno del almacén, si ya tiene su cuerpo.
fn opened_from_store(m: StoredMessage) -> Option<Abierto> {
    let texto = m.text_body?;
    let (nombre, direccion) = split_sender(&m.from_addr);
    let responder_a = m
        .reply_to
        .filter(|r| !r.trim().is_empty())
        .map(|r| split_sender(&r).1)
        .unwrap_or(direccion);
    Some(Abierto {
        texto,
        recortado: m.truncated,
        adjuntos: m
            .attachments
            .into_iter()
            .map(|a| Adjunto {
                nombre: a
                    .name
                    .unwrap_or_else(|| format!("adjunto-{}", a.part_number)),
                parte: a.part_number,
                tipo: a.content_type,
            })
            .collect(),
        con_formato: m.html_body.map(|html| Sanitized {
            // Las imágenes que el saneador bloqueó quedan marcadas en el HTML
            // guardado: contarlas es lo que hace aparecer el botón de traerlas.
            imagenes_bloqueadas: blocked_images(&html),
            html,
            recortado: m.truncated,
        }),
        message_id: m.message_id.unwrap_or_default(),
        // El almacén no guarda la cadena de `References`: la respuesta se
        // engancha igual por `In-Reply-To`.
        referencias: Vec::new(),
        responder_a,
        nombre,
        smime: m.smime,
        pgp: m.pgp,
        authentication: m.authentication,
        // Vacío acá: el `authserv-id` de confianza no está en el mensaje del
        // almacén. Lo completa `open_message` después, preguntándole al almacén
        // por la cuenta, y sólo si hay un `authserv-id` observado que cotejar.
        trusted_authserv_id: String::new(),
    })
}

/// Las cuentas que tienen correo, con su contador de sin leer.
pub async fn cuentas() -> Result<Vec<Cuenta>, String> {
    let json = llamar("MailboxStatus", &()).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer la lista de cuentas: {e}"))
}

/// Las casillas de una cuenta.
///
/// Del almacén si las tiene; si no, del servidor.
pub async fn casillas(account_id: &str) -> Result<Vec<Casilla>, String> {
    if let Ok(guardadas) = stored_mailboxes(account_id).await {
        if !guardadas.is_empty() {
            return Ok(guardadas
                .into_iter()
                .map(|c| Casilla {
                    uso: usage_for_role(&c.role).to_string(),
                    ruta: c.name,
                    nombre: c.display_name,
                    seleccionable: true,
                })
                .collect());
        }
    }
    let json = llamar("ListMailboxes", &(account_id,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudieron leer las carpetas: {e}"))
}

/// Los últimos mensajes de una casilla.
///
/// La casilla va siempre, incluso para la de entrada: los **UID son por
/// casilla**, así que pedir mensajes sin decir de dónde es pedir cualquiera.
///
/// **Primero del almacén del sistema**, que ya está en disco y no espera a la
/// red; el sincronizador lo mantiene al día en segundo plano. Sólo si el
/// almacén no tiene esa casilla se le pregunta al servidor.
pub async fn mensajes(account_id: &str, casilla: &str) -> Result<Vec<Resumen>, String> {
    match stored_messages(account_id, casilla).await {
        StoredMessages::Hit(guardados) => return Ok(guardados),
        // El «no» al almacén no se tapa yendo al servidor: la ventana lo
        // muestra como «sin permiso» y ofrece volver a pedirlo.
        StoredMessages::Denied => return Err(STORE_PERMISSION_DENIED.to_string()),
        StoredMessages::Miss => {}
    }
    let json = llamar("ListMessages", &(account_id, casilla)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer el correo: {e}"))
}

/// Busca en una casilla, del lado del servidor.
///
/// `terminos` es JSON con lo que se busca —**qué**, no un criterio de IMAP—:
/// el criterio lo arma el sincronizador. Ver `sync/src/consulta.rs`.
/// Una imagen de un mensaje, ya traída por el servicio.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Imagen {
    /// El tipo, tal como lo aceptó el servicio y no como lo dijo el servidor.
    pub tipo: String,
    pub base64: String,
}

/// Trae una imagen de un mensaje.
///
/// **La pide el servicio, no esta ventana**, y ése es el punto: una petición
/// hecha desde el motor que dibuja esto llevaría el idioma de la sesión, el
/// tamaño de la ventana y las galletas guardadas, y la dirección la puso quien
/// mandó el correo. Ver `imagenes.rs` del sincronizador.
pub async fn imagen(url: &str) -> Result<Imagen, String> {
    let json = llamar("FetchImage", &(url,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer la imagen: {e}"))
}

pub async fn buscar(
    account_id: &str,
    casilla: &str,
    terminos: &str,
) -> Result<Vec<Resumen>, String> {
    let json = llamar("SearchMessages", &(account_id, casilla, terminos)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer la búsqueda: {e}"))
}

/// El texto de un mensaje.
///
/// Del almacén si ya tiene el cuerpo —el sincronizador trae en segundo plano
/// los de lo más nuevo de la bandeja de entrada—; si no, del servidor en el
/// momento.
pub async fn open_message(
    account_id: &str,
    casilla: &str,
    uid: u32,
    store_id: Option<i64>,
) -> Result<Abierto, String> {
    if let Some(id) = store_id {
        if let Ok(json) = call_store("GetMessage", &(account_id, id)).await {
            if let Ok(Some(guardado)) = serde_json::from_str::<Option<StoredMessage>>(&json) {
                if !is_requested(&guardado, casilla, uid) {
                    // Otro mensaje con el mismo número: se va al servidor por
                    // el que se pidió.
                } else if let Some(mut abierto) = opened_from_store(guardado) {
                    // El `authserv-id` de confianza sólo hace falta si hay uno
                    // observado que cotejar: sin cabecera de confianza —o sin un
                    // `authserv-id` en ella— no hay nada que afirmar, y se evita
                    // preguntarle al almacén de más. La comparación la hace la
                    // ventana (`tools/autenticacion.ts`); acá sólo se traen los
                    // dos valores.
                    if abierto
                        .authentication
                        .as_ref()
                        .and_then(|a| a.authserv_id.as_deref())
                        .is_some_and(|id| !id.trim().is_empty())
                    {
                        abierto.trusted_authserv_id = trusted_authserv_id(account_id).await;
                    }
                    return Ok(abierto);
                }
            }
        }
    }
    let json = llamar("GetMessage", &(account_id, casilla, uid)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer el mensaje: {e}"))
}

/// Marca un mensaje como leído en el servidor.
///
/// Lo pide la ventana **explícitamente** y no pasa por haberlo abierto en el
/// panel: el sincronizador trae todo con `BODY.PEEK`, que mira sin marcar. Que
/// pasar por encima de un mensaje con las flechas te vacíe el contador de sin
/// leer es de los errores más molestos que puede tener un cliente de correo.
/// Cómo terminó un movimiento en el servidor: `entero`, o `sin_borrar_el_viejo`
/// si la copia llegó al destino pero el original no se pudo sacar de donde
/// estaba (servidor sin `MOVE` ni `UIDPLUS`).
fn outcome_of(json: &str) -> Result<String, String> {
    serde_json::from_str(json).map_err(|e| format!("respuesta inesperada del sincronizador: {e}"))
}

/// Mueve un mensaje a otra carpeta del servidor (archivar es esto, hacia la
/// carpeta con uso `archivo`).
pub async fn move_message(
    account_id: &str,
    mailbox: &str,
    uid: u32,
    destination: &str,
) -> Result<String, String> {
    outcome_of(&llamar("MoveMessage", &(account_id, mailbox, uid, destination)).await?)
}

/// Lo manda a la papelera del servidor. Si la cuenta no tiene papelera, el
/// sincronizador falla en vez de borrar para siempre.
pub async fn delete_message(account_id: &str, mailbox: &str, uid: u32) -> Result<String, String> {
    outcome_of(&llamar("DeleteMessage", &(account_id, mailbox, uid)).await?)
}

pub async fn marcar_leido(account_id: &str, casilla: &str, uid: u32) -> Result<(), String> {
    llamar_sin_respuesta("MarkRead", &(account_id, casilla, uid))
        .await
        .map_err(|e| format!("no se pudo marcar como leído: {e}"))
}

/// Un archivo para pegar a un mensaje, ya leído.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AdjuntoParaMandar {
    pub nombre: String,
    pub tipo: String,
    /// El contenido en base64, que es como lo espera el servicio y como va a
    /// salir en el mensaje.
    pub contenido: String,
    /// Cuánto pesa el archivo de verdad, para poder decirlo.
    pub bytes: u64,
}

/// Lo que devuelve el servicio al pedir un adjunto.
#[derive(Debug, Clone, Deserialize)]
struct AdjuntoBajado {
    /// El contenido, en base64.
    contenido: String,
    /// Si el servidor mandó justo el tope: puede faltar el final.
    #[serde(default)]
    recortado: bool,
}

/// Baja un adjunto y lo escribe donde la persona haya elegido.
///
/// **Escribe esta aplicación y no el servicio.** El servicio corre como la
/// persona y podría escribir en cualquier archivo suyo; pasarle una ruta sería
/// dejar que la ventana elija dónde escribe. La regla es la misma que para
/// mandar, al revés: el proceso que toca el disco es aquel cuyo dueño eligió la
/// ruta.
///
/// Devuelve si el archivo puede estar cortado, para que la ventana lo diga.
/// Guardar un archivo incompleto sin avisar deja algo que no abre ningún
/// programa y ninguna explicación de por qué.
pub async fn guardar_adjunto(
    account_id: &str,
    casilla: &str,
    uid: u32,
    parte: &str,
    destino: &str,
) -> Result<bool, String> {
    use base64::Engine;

    let json = llamar("GetAttachment", &(account_id, casilla, uid, parte)).await?;
    let bajado: AdjuntoBajado =
        serde_json::from_str(&json).map_err(|e| format!("no se pudo leer el adjunto: {e}"))?;

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(bajado.contenido.as_bytes())
        .map_err(|e| format!("el adjunto llegó mal: {e}"))?;

    escribir_entero(std::path::Path::new(destino), &bytes)?;
    Ok(bajado.recortado)
}

/// Escribe un archivo **entero o nada**.
///
/// `std::fs::write` abre con `truncate`, así que vacía el archivo que había
/// antes de escribir el primer byte: si el disco se llena a mitad de camino, lo
/// que queda es el archivo viejo destruido y el nuevo a medias. Guardar un
/// adjunto encima de algo que ya estaba no puede tener ese final.
///
/// Se escribe a un temporal en el **mismo directorio** —otro sistema de
/// archivos haría que `rename` no sea atómico— y recién con todos los bytes en
/// disco se reemplaza el destino.
///
/// El nombre del temporal no sale del destino ni de nada que haya elegido otro:
/// derivarlo del nombre del adjunto sería volver a meter en una ruta algo que
/// escribió quien mandó el mensaje.
fn escribir_entero(destino: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;

    let directorio = destino
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let unico = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temporal = directorio.join(format!(".vasak-mail-{unico}-{}", std::process::id()));

    let escritura = (|| -> std::io::Result<()> {
        let mut archivo = std::fs::File::create(&temporal)?;
        archivo.write_all(bytes)?;
        // Antes del `rename`: sin esto el nombre nuevo puede quedar apuntando a
        // un archivo cuyo contenido todavía no llegó al disco.
        archivo.sync_all()
    })();

    if let Err(e) = escritura {
        // El temporal queda a medias y no le sirve a nadie. Si tampoco se puede
        // borrar, no se pisa el error de verdad con el de la limpieza.
        let _ = std::fs::remove_file(&temporal);
        return Err(format!("no se pudo guardar: {e}"));
    }

    std::fs::rename(&temporal, destino).map_err(|e| {
        let _ = std::fs::remove_file(&temporal);
        format!("no se pudo guardar: {e}")
    })
}

/// Lee un archivo para adjuntarlo.
///
/// **Lo lee esta aplicación y no el servicio.** El servicio corre como la
/// persona y podría leer cualquier archivo suyo; pasarle una ruta sería dejar
/// que la ventana elija qué lee. Acá la ruta la eligió la persona en el diálogo
/// del sistema, que es lo que hace que sea suya.
///
/// El tope es del tamaño del archivo y no del mensaje armado. Un archivo de
/// veinte megas son casi veintisiete en base64, y casi todos los servidores de
/// correo cortan en veinticinco: mejor decirlo antes de leerlo entero que
/// después de que el servidor lo rechace.
pub fn leer_adjunto(ruta: &str) -> Result<AdjuntoParaMandar, String> {
    use base64::Engine;

    const MAXIMO: u64 = 20 * 1024 * 1024;

    let camino = std::path::Path::new(ruta);
    let datos =
        std::fs::metadata(camino).map_err(|e| format!("no se pudo leer el archivo: {e}"))?;
    if !datos.is_file() {
        return Err("eso no es un archivo".into());
    }
    if datos.len() > MAXIMO {
        return Err(format!(
            "el archivo pesa {} MB y el máximo son {} MB",
            datos.len() / (1024 * 1024),
            MAXIMO / (1024 * 1024)
        ));
    }

    let crudo = std::fs::read(camino).map_err(|e| format!("no se pudo leer el archivo: {e}"))?;

    Ok(AdjuntoParaMandar {
        // Sólo el nombre, nunca la ruta: el destinatario no tiene por qué
        // enterarse de en qué carpeta estaba el archivo.
        nombre: camino
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "adjunto".into()),
        // Vacío para que lo decida el servicio por la extensión, que es donde
        // vive esa tabla.
        tipo: String::new(),
        contenido: base64::engine::general_purpose::STANDARD.encode(&crudo),
        bytes: datos.len(),
    })
}

/// Lo que la persona escribió, camino al servicio.
///
/// **Sin el `De`**: lo pone el servicio con la dirección de la cuenta. Que lo
/// eligiera la ventana permitiría mandar desde una dirección que no es la que
/// autentica, y eso hace que el servidor rechace — o peor, que el mensaje llegue
/// y lo marquen como falsificado.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Borrador {
    pub para: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub asunto: String,
    #[serde(default)]
    pub cuerpo: String,
    /// El `Message-ID` del mensaje al que se responde. Es lo que engancha la
    /// respuesta a la conversación en el cliente de quien la recibe.
    #[serde(default)]
    pub en_respuesta_a: String,
    #[serde(default)]
    pub referencias: Vec<String>,
    /// Firmar el mensaje con S/MIME al salir. En el cable es `firmar`, como lo
    /// llama el servicio. Si no se pide **no se serializa**: la cola vieja se
    /// reescribe idéntica y el campo sólo aparece cuando de verdad se firma.
    #[serde(default, skip_serializing_if = "is_false", rename = "firmar")]
    pub sign: bool,
    /// El método de firma explícito (`metodo_firma` en el cable). Ausente no se
    /// serializa: la cola vieja y el envío con S/MIME (`firmar`) quedan idénticos.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "metodo_firma"
    )]
    pub sign_method: Option<SignMethod>,
    /// Cuándo recordar este mensaje si no hay respuesta, en epoch segundos. En el
    /// cable es `recordar_en`, como lo llama el servicio, y viaja como un campo
    /// más del `SendMessage` que ya existe. Si no se pide seguimiento **no se
    /// serializa**: la cola y los borradores viejos se reescriben idénticos.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "recordar_en"
    )]
    pub remind_at: Option<i64>,
    /// El método de cifrado (`metodo_cifrado` en el cable). Ausente no se
    /// serializa: la cola vieja y los envíos sin cifrar quedan idénticos.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "metodo_cifrado"
    )]
    pub encrypt_method: Option<EncryptMethod>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Cómo se firma un mensaje al salir, tal como lo nombra el servicio.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SignMethod {
    None,
    Smime,
    Pgp,
}

/// Cómo se cifra un mensaje al salir, tal como lo nombra el servicio.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EncryptMethod {
    Pgp,
}

/// Un mensaje esperando salir.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Saliente {
    pub id: String,
    pub account_id: String,
    pub borrador: Borrador,
    #[serde(default)]
    pub intentos: u32,
    /// `pendiente` o `trabado`. Trabado quiere decir que no se vuelve a
    /// intentar solo y que hace falta que la persona haga algo.
    #[serde(default)]
    pub estado: String,
    #[serde(default)]
    pub ultimo_error: String,
    /// Si está esperando la hora que se le pidió, en vez de estar saliendo.
    ///
    /// Lo calcula el servicio: la regla —vacío, ilegible, o ya pasó— vive
    /// **ahí** y no acá, porque en dos lados se separa.
    #[serde(default)]
    pub esperando_su_hora: bool,
}

/// Pone un mensaje en la cola de salida.
///
/// **Encola, no manda**: vuelve en cuanto el mensaje está a salvo en el disco
/// del servicio. Que apretar «Enviar» no espere al servidor es lo que hace que
/// cerrar la ventana, o quedarse sin luz, no pierda lo que se escribió.
///
/// Lo que sí vuelve en el acto es el rechazo de un borrador que no se puede
/// armar —una dirección mal escrita—, que es lo que hay que decir mientras la
/// persona lo tiene en pantalla.
///
/// `no_antes_de` es una hora en RFC 3339, o vacío para «cuando se pueda». Es lo
/// que da la ventana para arrepentirse: se encola pidiendo que no salga antes
/// de dentro de unos segundos, y deshacer es sacarlo de la cola a tiempo.
pub async fn enviar(
    account_id: &str,
    borrador: &Borrador,
    no_antes_de: &str,
) -> Result<String, String> {
    let json = serde_json::to_string(borrador)
        .map_err(|e| format!("no se pudo preparar el mensaje: {e}"))?;
    llamar("SendMessage", &(account_id, json.as_str(), no_antes_de)).await
}

/// Lo que está esperando salir.
pub async fn salientes() -> Result<Vec<Saliente>, String> {
    let json = llamar("ListOutbox", &()).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer la cola de salida: {e}"))
}

/// Saca un mensaje de la cola sin mandarlo. **Se pierde lo escrito.**
pub async fn descartar(id: &str) -> Result<(), String> {
    llamar_sin_respuesta("DiscardOutgoing", &(id,))
        .await
        .map_err(|e| format!("no se pudo descartar: {e}"))
}

// ── Posponer y seguimiento ─────────────────────────────────────────────────────
//
// La lógica vive en el servicio: acá sólo se le pide por el dueño comprobado y se
// leen sus respuestas. Posponer saca un mensaje de la vista hasta una hora; el
// seguimiento recuerda un mensaje enviado si no hubo respuesta.

/// Un mensaje pospuesto, tal como lo publica `ListSnoozed`. Campos con el nombre
/// del cable: si uno se renombrara de un lado y no del otro, la lista aparecería
/// vacía sin ningún error.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Pospuesto {
    pub message_id: String,
    pub casilla_origen: String,
    /// El UID en su casilla de origen, para poder devolverlo. Puede faltar.
    #[serde(default)]
    pub uid: Option<u32>,
    #[serde(default)]
    pub uidvalidity: Option<u32>,
    /// Cuándo vuelve a la vista, en epoch segundos.
    pub volver_a: i64,
}

/// Un seguimiento pendiente, tal como lo publica `ListFollowups`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Seguimiento {
    pub message_id: String,
    pub destinatarios: Vec<String>,
    /// Cuándo recordar el mensaje si no hubo respuesta, en epoch segundos.
    pub recordar_en: i64,
}

/// Pospone un mensaje hasta `return_at` (epoch segundos). El servicio lo saca de
/// la vista y lo devuelve a su casilla cuando llega la hora.
pub async fn snooze_message(
    account_id: &str,
    mailbox: &str,
    uid: u32,
    return_at: i64,
) -> Result<String, String> {
    outcome_of(&llamar("SnoozeMessage", &(account_id, mailbox, uid, return_at)).await?)
}

/// Los mensajes pospuestos de una cuenta.
pub async fn list_snoozed(account_id: &str) -> Result<Vec<Pospuesto>, String> {
    let json = llamar("ListSnoozed", &(account_id,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer los pospuestos: {e}"))
}

/// Cancela un posponer. El servicio contesta `devuelto`, `ya_no_estaba` —ya había
/// vuelto solo— o `no_estaba`.
pub async fn cancel_snooze(account_id: &str, message_id: &str) -> Result<String, String> {
    outcome_of(&llamar("CancelSnooze", &(account_id, message_id)).await?)
}

/// Los seguimientos pendientes de una cuenta.
pub async fn list_followups(account_id: &str) -> Result<Vec<Seguimiento>, String> {
    let json = llamar("ListFollowups", &(account_id,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer los seguimientos: {e}"))
}

/// Cancela un seguimiento. El servicio contesta `cancelado` o `no_estaba`.
pub async fn cancel_followup(account_id: &str, message_id: &str) -> Result<String, String> {
    outcome_of(&llamar("CancelFollowup", &(account_id, message_id)).await?)
}

// ── Reglas de correo ───────────────────────────────────────────────────────────
//
// El motor de reglas vive en el servicio: acá sólo se le pide el CRUD por el
// dueño comprobado y se parsea lo que publica. Los nombres de los campos van con
// el nombre del cable (renames al español): si uno se renombrara de un lado y no
// del otro, la regla aparecería con el campo vacío sin ningún error.

/// Con qué criterio una condición compara un campo del mensaje.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub enum Operador {
    #[serde(rename = "todas")]
    All,
    #[serde(rename = "cualquiera")]
    Any,
}

/// El campo del mensaje que mira una condición.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub enum Campo {
    #[serde(rename = "de")]
    From,
    #[serde(rename = "para")]
    To,
    #[serde(rename = "cc")]
    Cc,
    #[serde(rename = "asunto")]
    Subject,
    #[serde(rename = "responder_a")]
    ReplyTo,
    #[serde(rename = "list_id")]
    ListId,
    #[serde(rename = "tamano")]
    Size,
    #[serde(rename = "tiene_adjuntos")]
    HasAttachments,
}

/// La prueba que aplica una condición sobre el campo.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub enum Prueba {
    #[serde(rename = "contiene")]
    Contains,
    #[serde(rename = "igual")]
    Equals,
    #[serde(rename = "empieza_con")]
    StartsWith,
    #[serde(rename = "mayor")]
    GreaterThan,
    #[serde(rename = "menor")]
    LessThan,
}

/// Una condición: `campo` `prueba` `valor`, quizá negada.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Condicion {
    #[serde(rename = "campo")]
    pub field: Campo,
    #[serde(rename = "prueba")]
    pub test: Prueba,
    #[serde(rename = "valor")]
    pub value: String,
    #[serde(rename = "negar")]
    pub negate: bool,
}

/// Cómo se combinan las condiciones de una regla.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Coincidencia {
    #[serde(rename = "operador")]
    pub operator: Operador,
    #[serde(rename = "condiciones")]
    pub conditions: Vec<Condicion>,
}

/// Lo que hace una regla cuando coincide.
///
/// Externally-tagged a propósito: las variantes unitarias van como cadena
/// (`"marcar_leido"`) y `mover_a` como objeto (`{"mover_a": "Carpeta"}`), que es
/// exactamente la forma del cable.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub enum Accion {
    #[serde(rename = "marcar_leido")]
    MarkRead,
    #[serde(rename = "destacar")]
    Flag,
    #[serde(rename = "borrar")]
    Delete,
    #[serde(rename = "mover_a")]
    MoveTo(String),
}

/// Una regla de correo, tal como la publica `ListRules` y como la toman
/// `CreateRule`/`UpdateRule`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Regla {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "nombre")]
    pub name: String,
    #[serde(rename = "activa")]
    pub active: bool,
    #[serde(rename = "coincidencia")]
    pub matching: Coincidencia,
    #[serde(rename = "acciones")]
    pub actions: Vec<Accion>,
    #[serde(rename = "detener")]
    pub stop: bool,
}

/// El conjunto entero de reglas de una cuenta, tal como lo publica `ListRules`.
///
/// `watermark` la publica el servicio para su sincronización y la ventana no la
/// edita: se parsea como JSON opaco para no romperse si el servicio le agrega
/// campos. [`list_rules`] devuelve sólo `rules`, que es lo único que la ventana
/// muestra; el orden del vector **es** la prioridad.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ConjuntoReglas {
    #[serde(rename = "cuenta")]
    pub account: String,
    pub version: u32,
    #[serde(rename = "reglas")]
    pub rules: Vec<Regla>,
    #[serde(rename = "marca_de_agua", default)]
    pub watermark: Option<serde_json::Value>,
}

/// Las reglas de una cuenta, en orden de prioridad.
pub async fn list_rules(account_id: &str) -> Result<Vec<Regla>, String> {
    let json = llamar("ListRules", &(account_id,)).await?;
    let conjunto: ConjuntoReglas =
        serde_json::from_str(&json).map_err(|e| format!("no se pudieron leer las reglas: {e}"))?;
    Ok(conjunto.rules)
}

/// Crea una regla. `rule_json` es una [`Regla`] serializada (sin `id`, que lo
/// asigna el servicio). Devuelve el id (UUID) asignado. Puede fallar con el
/// `AccessDenied` del gate o con `InvalidArgs` —bandeja sin sincronizar, JSON
/// malo o topes excedidos—, que `llamar` propaga como texto.
pub async fn create_rule(account_id: &str, rule_json: &str) -> Result<String, String> {
    llamar("CreateRule", &(account_id, rule_json)).await
}

/// Reemplaza una regla existente. `rule_json` es una [`Regla`] serializada con su
/// `id`.
pub async fn update_rule(account_id: &str, rule_json: &str) -> Result<(), String> {
    llamar_sin_respuesta("UpdateRule", &(account_id, rule_json)).await
}

/// Borra una regla por su id.
pub async fn delete_rule(account_id: &str, rule_id: &str) -> Result<(), String> {
    llamar_sin_respuesta("DeleteRule", &(account_id, rule_id)).await
}

/// Reordena las reglas: `ids` en el nuevo orden de prioridad. Se serializa a un
/// array JSON para el `ids_json` que espera el servicio.
pub async fn reorder_rules(account_id: &str, ids: Vec<String>) -> Result<(), String> {
    let ids_json = serde_json::to_string(&ids)
        .map_err(|e| format!("no se pudo serializar el orden de reglas: {e}"))?;
    llamar_sin_respuesta("ReorderRules", &(account_id, ids_json)).await
}

// ── Identidad S/MIME ─────────────────────────────────────────────────────────
//
// El certificado y su clave los guarda el sincronizador (en `vasak-keyring`),
// nunca esta ventana. Lo único que cruza el bus son dos secretos —el `.p12` y la
// contraseña que lo abre— y cada uno va en su propio **memfd sellado**: memoria
// que el servicio puede leer pero que ya nadie, ni esta ventana después, puede
// cambiar. El servicio exige el sello de escritura y rebobina el fd para leerlo.

/// El estado de la identidad S/MIME de una cuenta, tal como lo publica
/// `GetSmimeIdentity`. Sin identidad, `present` es `false` y los demás `None`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct EstadoSmime {
    #[serde(default)]
    pub present: bool,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub not_after: Option<String>,
}

/// Un memfd de sólo lectura con `bytes` adentro, para pasarle un secreto al
/// sincronizador por el bus.
///
/// El servicio exige `F_SEAL_WRITE`: sin él rechaza el fd como `Malformed`, y lo
/// mismo si el fd es un pipe, un socket o un archivo regular. Sellar también
/// contra crecer, encoger y sellar de nuevo deja la memoria fija: lo que el
/// servicio lee es exactamente lo que se escribió acá. No se rebobina —el
/// servicio busca el inicio antes de leer—.
pub(crate) fn sealed_memfd(bytes: &[u8]) -> Result<OwnedFd, String> {
    use std::io::Write;

    use rustix::fs::{fcntl_add_seals, memfd_create, MemfdFlags, SealFlags};

    let fd = memfd_create(
        "vasak-mail-smime",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )
    .map_err(|e| format!("no se pudo reservar memoria sellada: {e}"))?;
    let mut archivo = std::fs::File::from(fd);
    archivo
        .write_all(bytes)
        .map_err(|e| format!("no se pudo escribir la memoria sellada: {e}"))?;
    let fd = OwnedFd::from(archivo);
    fcntl_add_seals(
        &fd,
        SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL,
    )
    .map_err(|e| format!("no se pudo sellar la memoria: {e}"))?;
    Ok(fd)
}

/// El código corto y estable de un fallo al importar una identidad S/MIME, para
/// que la ventana elija el mensaje en el idioma de la sesión.
///
/// Espejo de [`describe`]/[`denied_by_store`]: clasifica por el nombre del error
/// de D-Bus que trae el servicio (`ar.net.vasak.os.AccountsSync.WrongPassword` y
/// los demás). Un error sin un nombre conocido cae en `Failed`, que la ventana
/// muestra como mensaje genérico.
pub(crate) fn smime_error_code(error: &StoreError) -> &'static str {
    let StoreError::Store {
        name: Some(name), ..
    } = error
    else {
        return "Failed";
    };
    for codigo in [
        "WrongPassword",
        "TooBig",
        "AddressMismatch",
        "UnsupportedLegacy",
        "Malformed",
        "KeyringLocked",
    ] {
        if name.contains(codigo) {
            return codigo;
        }
    }
    "Failed"
}

/// Importa una identidad S/MIME en una cuenta: el `.p12` y la contraseña, cada
/// uno en su memfd sellado ([`sealed_memfd`]). Devuelve el [`StoreError`] crudo
/// para que el comando lo clasifique con [`smime_error_code`].
///
/// Los dos fds van por `call_on`, que **preserva los descriptores**: zbus los
/// serializa como `h` y los adjunta al mensaje. Los `OwnedFd` los tiene el
/// llamador y se cierran cuando él los suelta, después de este `await`.
pub async fn importar_identidad_smime(
    account_id: &str,
    p12_fd: &OwnedFd,
    password_fd: &OwnedFd,
) -> Result<(), StoreError> {
    use zbus::zvariant::Fd;

    store()
        .map_err(|_| StoreError::NotRunning)?
        .call_on::<_, ()>(
            RUTA,
            INTERFAZ,
            "ImportSmimeIdentity",
            &(account_id, Fd::from(p12_fd), Fd::from(password_fd)),
        )
        .await
}

/// El estado de la identidad S/MIME de una cuenta.
pub async fn estado_identidad_smime(account_id: &str) -> Result<EstadoSmime, String> {
    let json = llamar("GetSmimeIdentity", &(account_id,)).await?;
    serde_json::from_str(&json).map_err(|e| format!("no se pudo leer el estado S/MIME: {e}"))
}

/// Quita la identidad S/MIME de una cuenta.
pub async fn quitar_identidad_smime(account_id: &str) -> Result<(), String> {
    llamar_sin_respuesta("RemoveSmimeIdentity", &(account_id,))
        .await
        .map_err(|e| format!("no se pudo quitar la identidad S/MIME: {e}"))
}

/// El estado de la identidad OpenPGP de una cuenta, tal como lo publica
/// `GetPgpIdentity`. Sin identidad, `present` es `false`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct EstadoPgp {
    #[serde(default)]
    pub present: bool,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub uids: Vec<String>,
}

/// Importa una identidad OpenPGP en una cuenta: la clave secreta y su
/// contraseña, cada una en su memfd sellado. Los errores son los mismos
/// nombres que los de S/MIME: se clasifican con [`smime_error_code`].
pub async fn importar_identidad_pgp(
    account_id: &str,
    key_fd: &OwnedFd,
    passphrase_fd: &OwnedFd,
) -> Result<(), StoreError> {
    use zbus::zvariant::Fd;

    store()
        .map_err(|_| StoreError::NotRunning)?
        .call_on::<_, ()>(
            RUTA,
            INTERFAZ,
            "ImportPgpIdentity",
            &(account_id, Fd::from(key_fd), Fd::from(passphrase_fd)),
        )
        .await
}

/// El estado de la identidad OpenPGP de una cuenta. El error es un código corto
/// ([`smime_error_code`]), como el de importar, para que la ventana lo traduzca.
pub async fn estado_identidad_pgp(account_id: &str) -> Result<EstadoPgp, String> {
    let json: String = store()
        .map_err(|_| "Failed".to_string())?
        .call_on(RUTA, INTERFAZ, "GetPgpIdentity", &(account_id,))
        .await
        .map_err(|e| smime_error_code(&e).to_string())?;
    serde_json::from_str(&json).map_err(|_| "Failed".to_string())
}

/// Si hay clave de cifrado usable para un destinatario: lo que devuelve
/// `ResolveRecipientKey`. `present` es sólo «hay subclave de cifrado usable».
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ClaveDestinatario {
    #[serde(default)]
    pub present: bool,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub expired: bool,
    #[serde(default)]
    pub revoked: bool,
}

/// Resuelve la clave de un destinatario (puede ir a la red por WKD). Mismo
/// código de error corto que el estado de la identidad.
pub async fn resolver_clave_destinatario(
    account_id: &str,
    address: &str,
) -> Result<ClaveDestinatario, String> {
    let json: String = store()
        .map_err(|_| "Failed".to_string())?
        .call_on(
            RUTA,
            INTERFAZ,
            "ResolveRecipientKey",
            &(account_id, address),
        )
        .await
        .map_err(|e| smime_error_code(&e).to_string())?;
    serde_json::from_str(&json).map_err(|_| "Failed".to_string())
}

/// Quita la identidad OpenPGP de una cuenta; mismo código de error.
pub async fn quitar_identidad_pgp(account_id: &str) -> Result<(), String> {
    store()
        .map_err(|_| "Failed".to_string())?
        .call_on::<_, ()>(RUTA, INTERFAZ, "RemovePgpIdentity", &(account_id,))
        .await
        .map_err(|e| smime_error_code(&e).to_string())
}

// ── Anclas de confianza S/MIME ───────────────────────────────────────────────
//
// El motor que valida la cadena X.509 y el almacén por cuenta —contra el que se
// valida— viven en `vasak-accounts` (tabla V22, D-Bus de la interfaz
// `AccountsStore`). Esta ventana sólo ofrece la **lista curada** que trae
// embebida (`anclas`), muestra el estado de cada ancla en la cuenta, y traduce
// «confiar»/«desconfiar» a `AddSmimeTrustAnchor`/`RemoveSmimeTrustAnchor`. El
// certificado viaja opaco: lo valida el almacén, no se parsea X.509 acá.
//
// `List` es estado público (no abre diálogo); `Add`/`Remove` cambian qué firmas
// se creen válidas, así que el almacén pide el permiso `store.email` —el mismo de
// leer el correo—, y un «no» recordado llega como [`STORE_PERMISSION_DENIED`],
// con el mismo flujo de volver a pedir permiso que el resto del almacén.

/// Las anclas de confianza S/MIME de una cuenta, reconciliadas con la lista
/// curada: cada ancla del catálogo con su estado de confianza, y después las que
/// importó la persona. Es sólo lectura de estado público: no abre diálogo.
pub async fn listar_anclas_smime(account_id: &str) -> Result<Vec<AnchorView>, String> {
    let anclas_cuenta: Vec<(String, String, String)> = store()?
        .call(RUTA_ALMACEN_METODO_LIST, &(account_id,))
        .await
        .map_err(|e| describe("ListSmimeTrustAnchors", &e))?;
    let cuenta: Vec<AccountAnchor> = anclas_cuenta
        .into_iter()
        .map(|(fingerprint, subject, not_after)| AccountAnchor {
            fingerprint,
            subject,
            not_after,
        })
        .collect();
    Ok(anclas::reconcile(anclas::catalog(), &cuenta))
}

/// Confía una ancla de la **lista curada** en una cuenta: busca su DER por huella
/// en el catálogo y lo manda a `AddSmimeTrustAnchor`. Si la huella no está en el
/// catálogo es un pedido inválido de la ventana (para importar una propia está
/// [`importar_ancla_smime`]). Agregar la misma ancla dos veces no molesta: el
/// almacén devuelve `false` y acá da igual.
pub async fn confiar_ancla_smime(account_id: &str, fingerprint: &str) -> Result<(), String> {
    let ancla = anclas::catalog()
        .iter()
        .find(|a| a.fingerprint == fingerprint)
        .ok_or_else(|| "la huella no está en la lista curada".to_string())?;
    agregar_ancla(account_id, ancla.der.clone()).await
}

/// Importa una ancla de confianza S/MIME **propia** (la CA de una organización)
/// desde el DER o PEM que leyó el comando, y la manda a `AddSmimeTrustAnchor`. El
/// certificado es público —no es un secreto, a diferencia del `.p12` de la
/// identidad—: viaja como bytes, sin memfd. Lo valida el almacén.
pub async fn importar_ancla_smime(account_id: &str, contenido: &[u8]) -> Result<(), String> {
    let der = anclas::any_to_der(contenido)?;
    agregar_ancla(account_id, der).await
}

/// Manda un DER a `AddSmimeTrustAnchor`. El `bool` que devuelve —`true` si
/// insertó, `false` si ya estaba— no cambia lo que ve la ventana: en los dos
/// casos la ancla queda confiada.
async fn agregar_ancla(account_id: &str, der: Vec<u8>) -> Result<(), String> {
    store()?
        .call::<_, bool>(RUTA_ALMACEN_METODO_ADD, &(account_id, der))
        .await
        .map(|_| ())
        .map_err(|e| describe_o_denegado("AddSmimeTrustAnchor", &e))
}

/// Desconfía una ancla de una cuenta por su huella (`RemoveSmimeTrustAnchor`).
/// Sirve tanto para una del catálogo como para una propia. El `bool` —`true` si
/// borró, `false` si no había ninguna con esa huella— no cambia lo que ve la
/// ventana: en los dos casos la ancla deja de estar confiada.
pub async fn desconfiar_ancla_smime(account_id: &str, fingerprint: &str) -> Result<(), String> {
    store()?
        .call::<_, bool>(RUTA_ALMACEN_METODO_REMOVE, &(account_id, fingerprint))
        .await
        .map(|_| ())
        .map_err(|e| describe_o_denegado("RemoveSmimeTrustAnchor", &e))
}

/// Como [`describe`], pero cuando el error es un «no» recordado del almacén
/// (`AccessDenied`) devuelve la marca [`STORE_PERMISSION_DENIED`] en vez del texto
/// crudo: confiar o desconfiar una ancla pide el permiso `store.email`, y la
/// ventana pinta ese caso con su botón de volver a pedir, igual que al leer el
/// correo. Cualquier otro error va descrito tal cual.
fn describe_o_denegado(metodo: &str, error: &StoreError) -> String {
    let mensaje = describe(metodo, error);
    if denied_by_store(&mensaje) {
        STORE_PERMISSION_DENIED.to_string()
    } else {
        mensaje
    }
}

/// Los nombres de los métodos del almacén para las anclas, en la interfaz
/// `AccountsStore` (la misma de `GetTrustedAuthservId`). Se nombran una vez acá.
const RUTA_ALMACEN_METODO_LIST: &str = "ListSmimeTrustAnchors";
const RUTA_ALMACEN_METODO_ADD: &str = "AddSmimeTrustAnchor";
const RUTA_ALMACEN_METODO_REMOVE: &str = "RemoveSmimeTrustAnchor";

/// El evento que ve la ventana cuando llega correo.
pub const EVENTO: &str = "correo-cambio";

/// El evento que ve la ventana cuando cambian las reglas de una cuenta. Sin
/// detalle, como el de correo: dice «volvé a leer las reglas» y la ventana
/// relee con [`list_rules`]. Se emite aparte para no obligar a releer el correo
/// —que es frecuente— cada vez que se toca una regla, ni al revés.
pub const EVENTO_REGLAS: &str = "reglas-cambio";

/// Escucha al sincronizador y le avisa a la ventana.
///
/// Sin esto habría que apretar «Actualizar» para enterarse de algo que el
/// servicio ya sabe: mantiene una conexión abierta con el servidor esperando el
/// aviso, justamente para que el correo nuevo aparezca en el momento. Tirarlo por
/// la borda con un sondeo cada tantos segundos sería gastar batería para
/// enterarse más tarde.
///
/// Se traducen las tres señales: `MessagesChanged` es que cambió la lista,
/// `MailboxChanged` que cambió el contador y `OutboxChanged` que algo salió o se
/// trabó. Las tres quieren decir lo mismo para esta ventana —volvé a leer— y
/// ninguna trae detalle, a propósito: quien la recibe relee y ve el estado
/// completo, en vez de reconciliar avisos que se pueden perder.
pub fn escuchar(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        // **En bucle, no una sola vez.** El bus de sesión se puede cortar —se
        // reinicia el servicio, se reinicia el bus— y con un solo intento la
        // ventana se quedaba sin avisos hasta que alguien cerrara y volviera a
        // abrir la aplicación. El síntoma sería correo que deja de aparecer solo
        // y nada que lo explique.
        let owner_changed = &OWNER_CHANGED;
        loop {
            if let Err(e) = seguir(&app).await {
                // Que no se pueda escuchar no rompe nada: el botón de actualizar
                // sigue estando. Queda dicho para que no parezca que el correo
                // nuevo no llega por otro motivo.
                //
                // A stderr, que en una sesión de escritorio termina en el diario
                // del sistema. El plugin del diario cubre los pánicos; esto no
                // lo es —la ventana sigue andando— y aun así hay que poder verlo.
                eprintln!("[correo] no se pueden recibir avisos de correo nuevo: {e}");
            }
            // Con espera, o un bus que no está recibe un intento por milisegundo
            // y la ventana gasta más batería reconectando que mostrando correo.
            // Salvo cuando el nombre cambió de dueño: ahí el bus está, y cada
            // segundo sin escuchar es correo nuevo que la ventana no ve.
            tokio::time::sleep(ESPERA_TRAS_CAMBIO_DE_DUENO).await;
            if !owner_changed.swap(false, std::sync::atomic::Ordering::Relaxed) {
                tokio::time::sleep(ESPERA_ENTRE_INTENTOS - ESPERA_TRAS_CAMBIO_DE_DUENO).await;
            }
        }
    });
}

/// Cuánto se juntan los avisos seguidos antes de pasarlos a la ventana.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// Cuánto se espera antes de volver a engancharse a los avisos.
///
/// Quince segundos: corto para que reconectar no se note, y largo para no
/// martillar un bus que no está.
const ESPERA_ENTRE_INTENTOS: std::time::Duration = std::time::Duration::from_secs(15);

/// Cuánto se espera si la escucha terminó porque el nombre cambió de dueño:
/// lo justo para que el dueño nuevo termine de arrancar.
const ESPERA_TRAS_CAMBIO_DE_DUENO: std::time::Duration = std::time::Duration::from_secs(1);

/// Si la última escucha terminó por un cambio de dueño del nombre.
static OWNER_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Las señales del correo en vivo, sólo del dueño comprobado del nombre del
/// sincronizador y de su objeto: cualquier proceso de la sesión puede emitir
/// una señal con esta interfaz.
fn live_rule(owner: &Verified, member: &'static str) -> zbus::Result<zbus::MatchRule<'static>> {
    Ok(zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(owner.owner.clone())?
        .path(RUTA)?
        .interface(INTERFAZ)?
        .member(member)?
        .build())
}

/// La señal del bus de que el nombre del sincronizador cambió de dueño: hay
/// que volver a comprobar antes de creerle nada al nuevo.
fn owner_rule() -> zbus::Result<zbus::MatchRule<'static>> {
    Ok(zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, SERVICIO)?
        .build())
}

/// Qué dice cada señal que llega por el bus. Las de correo quieren lo mismo
/// —«relé el correo»—; `RulesChanged` pide releer las reglas; el cambio de dueño
/// obliga a comprobar desde cero.
#[derive(Clone, Copy)]
enum Aviso {
    Correo,
    Reglas,
    DuenoCambio,
}

async fn seguir(app: &tauri::AppHandle) -> Result<(), String> {
    use futures_util::StreamExt;
    use tauri::Emitter;

    let client = store()?;
    let owner = client.verified().await.map_err(|e| e.to_string())?;
    let conexion = &owner.connection;

    // Un flujo por señal, con su regla de coincidencia. La regla se le pide al
    // bus para que no despierte a este proceso por cada mensaje que pasa por la
    // sesión, que son muchos. Lo que cambia en el almacén y en su estado lo
    // avisa `tauri-plugin-vsk-store`.
    let mut flujos = Vec::new();
    for señal in ["MessagesChanged", "MailboxChanged", "OutboxChanged"] {
        let regla = live_rule(&owner, señal)
            .map_err(|e| format!("no se pudo armar el filtro de «{señal}»: {e}"))?;
        let flujo = zbus::MessageStream::for_match_rule(regla, conexion, None)
            .await
            .map_err(|e| format!("no se pudo escuchar «{señal}»: {e}"))?;
        flujos.push(flujo.map(|m| m.map(|_| Aviso::Correo)).boxed());
    }
    // Las reglas van en su propio evento: tocar una regla es raro, llega correo
    // seguido, y no se quiere releer lo uno por lo otro.
    let reglas = zbus::MessageStream::for_match_rule(
        live_rule(&owner, "RulesChanged")
            .map_err(|e| format!("no se pudo armar el filtro de «RulesChanged»: {e}"))?,
        conexion,
        None,
    )
    .await
    .map_err(|e| format!("no se pudo escuchar «RulesChanged»: {e}"))?;
    flujos.push(reglas.map(|m| m.map(|_| Aviso::Reglas)).boxed());
    let dueno = zbus::MessageStream::for_match_rule(
        owner_rule().map_err(|e| format!("no se pudo armar el filtro del dueño: {e}"))?,
        conexion,
        None,
    )
    .await
    .map_err(|e| format!("no se pudo escuchar al dueño del nombre: {e}"))?;
    flujos.push(dueno.map(|m| m.map(|_| Aviso::DuenoCambio)).boxed());
    let mut avisos = futures_util::stream::select_all(flujos);

    while let Some(aviso) = avisos.next().await {
        let Ok(aviso) = aviso else {
            continue;
        };
        // Se juntan los que llegan seguidos: la ventana relee una vez. Sin
        // detalle: el evento dice «volvé a leer», y la ventana relee y ve el
        // estado completo.
        let mut changed = matches!(aviso, Aviso::Correo);
        let mut rules_changed = matches!(aviso, Aviso::Reglas);
        let mut gone = matches!(aviso, Aviso::DuenoCambio);
        if !gone {
            tokio::time::sleep(SETTLE).await;
        }
        while let Some(Some(next)) = futures_util::FutureExt::now_or_never(avisos.next()) {
            match next {
                Ok(Aviso::Correo) => changed = true,
                Ok(Aviso::Reglas) => rules_changed = true,
                Ok(Aviso::DuenoCambio) => gone = true,
                Err(_) => {}
            }
        }
        if changed {
            let _ = app.emit(EVENTO, ());
        }
        if rules_changed {
            let _ = app.emit(EVENTO_REGLAS, ());
        }
        if gone {
            // Otro tiene el nombre, o se fue: se vuelve a comprobar desde cero.
            client.forget().await;
            OWNER_CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
            return Err("el nombre del sincronizador cambió de dueño".into());
        }
    }

    Err("el bus de sesión cerró la conexión".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **El límite de esta aplicación**, escrito como test para que sacarlo sea
    /// una decisión y no un descuido.
    ///
    /// No hay ninguna capacidad que pedir acá, y eso es el punto: el correo
    /// llega ya leído desde el sincronizador. Si algún día aparece un
    /// `account.email` en este archivo, quiere decir que la ventana empezó a
    /// hablar IMAP por su cuenta — y con eso se pierde la propiedad de que la
    /// aplicación más expuesta del escritorio no tenga ninguna credencial.
    #[test]
    fn esta_aplicacion_no_pide_ninguna_capacidad() {
        // Se busca la cadena **entre comillas**, que es la única forma de que
        // una capacidad llegue a un pedido de verdad. Nombrarla en un comentario
        // —como los de este archivo, que explican justamente que no se pide— no
        // dispara nada.
        let entre_comillas = format!("{}account.", '"');
        for archivo in [
            include_str!("correo.rs"),
            include_str!("comandos.rs"),
            include_str!("lib.rs"),
        ] {
            assert!(
                !archivo.contains(&entre_comillas),
                "apareció una capacidad donde no debería haber ninguna"
            );
        }
    }

    /// El «no» de la persona al almacén se reconoce por el nombre del error de
    /// D-Bus que deja [`describe`], y **sólo** ése.
    #[test]
    fn el_no_al_almacen_es_access_denied() {
        assert!(denied_by_store(
            "ListMessages: org.freedesktop.DBus.Error.AccessDenied: sin permiso"
        ));
    }

    /// El fail-closed del chequeo de dueño —impostor, o nadie con el nombre— no
    /// es un «sin permiso»: ahí la ventana va al servidor, no ofrece el botón.
    /// Son los mensajes de `StoreError::Impostor` / `NotRunning` tal como los
    /// deja [`describe`].
    #[test]
    fn el_fail_closed_del_dueno_no_es_un_no_al_permiso() {
        assert!(!denied_by_store(
            "ListMessages: el nombre del servicio de sincronización lo tiene otro programa"
        ));
        assert!(!denied_by_store(
            "ListMessages: el servicio de sincronización no está funcionando"
        ));
    }

    /// Cualquier otro fallo del almacén tampoco: un error de límite, uno de
    /// servicio desconocido, o uno sin nombre, llevan al servidor, no al botón.
    #[test]
    fn los_demas_fallos_del_almacen_no_son_un_no_al_permiso() {
        assert!(!denied_by_store(
            "ListMessages: org.freedesktop.DBus.Error.LimitsExceeded: esperá"
        ));
        assert!(!denied_by_store(
            "ListMessages: org.freedesktop.DBus.Error.ServiceUnknown: no está"
        ));
        assert!(!denied_by_store(
            "ListMessages: respuesta inválida del almacén"
        ));
    }

    #[test]
    fn se_lee_lo_que_publica_el_sincronizador() {
        let json = r#"[
            {"account_id":"a","display_name":"Trabajo","mensajes":120,"sin_leer":3,"error":""},
            {"account_id":"b","display_name":"Casa","mensajes":0,"sin_leer":0,"error":"no se pudo"}
        ]"#;
        let cuentas: Vec<Cuenta> = serde_json::from_str(json).unwrap();

        assert_eq!(cuentas[0].sin_leer, 3);
        assert_eq!(cuentas[0].error, "");
        // El error viaja: hay que poder decir «no se pudo» y no un cero que
        // parece «no tenés correo».
        assert_eq!(cuentas[1].error, "no se pudo");
    }

    /// Los campos vienen del sincronizador tal como los nombra; si alguno se
    /// renombrara de un lado y no del otro, la lista aparecería vacía sin ningún
    /// error. Este test es el que lo diría.
    #[test]
    fn el_resumen_de_un_mensaje_se_lee_entero() {
        let json = r#"{
            "uid": 42, "de": "Ana Pérez", "direccion": "ana@ejemplo.com",
            "asunto": "Reunión", "fecha": "2026-09-15T14:30:00+00:00",
            "sin_leer": true, "con_adjuntos": false
        }"#;
        let resumen: Resumen = serde_json::from_str(json).unwrap();

        assert_eq!(resumen.uid, 42);
        assert_eq!(resumen.de, "Ana Pérez");
        assert_eq!(resumen.direccion, "ana@ejemplo.com");
        assert!(resumen.sin_leer);
    }

    #[test]
    fn un_mensaje_abierto_dice_si_se_corto_y_si_trae_algo() {
        let json = r#"{"texto":"Hola","recortado":true,"adjuntos":[{"parte":"2","nombre":"x.pdf","tipo":"application/pdf"}]}"#;
        let abierto: Abierto = serde_json::from_str(json).unwrap();

        assert_eq!(abierto.texto, "Hola");
        assert!(abierto.recortado);
        assert_eq!(abierto.adjuntos.len(), 1);
        assert_eq!(abierto.adjuntos[0].nombre, "x.pdf");
        // Y lo de responder puede no venir: un mensaje sin `Message-ID` existe.
        assert_eq!(abierto.message_id, "");
    }

    /// Sin esto la respuesta llega como un mensaje suelto y la conversación se
    /// parte en el cliente de quien la recibe.
    #[test]
    fn un_mensaje_abierto_trae_con_que_responderlo() {
        let json = r#"{
            "texto": "Hola", "recortado": false, "adjuntos": [],
            "message_id": "<a@x>", "referencias": ["<a@x>"],
            "responder_a": "ana@ejemplo.com", "nombre": "Ana"
        }"#;
        let abierto: Abierto = serde_json::from_str(json).unwrap();

        assert_eq!(abierto.message_id, "<a@x>");
        assert_eq!(abierto.responder_a, "ana@ejemplo.com");
        assert_eq!(abierto.referencias, vec!["<a@x>"]);
    }

    /// Un mensaje real trae las dos cosas a la vez: adjuntos **y** con qué
    /// responderlo. Los dos tests de arriba miran una mitad cada uno, y así una
    /// mitad puede quedarse con la forma vieja del otro lado sin que nada se
    /// queje — que es exactamente lo que pasó cuando `adjuntos` dejó de ser un
    /// booleano. Éste lee la carga entera, tal como la arma el sincronizador.
    #[test]
    fn un_mensaje_con_adjuntos_tambien_se_puede_responder() {
        let json = r#"{
            "texto": "Te mando el presupuesto.", "recortado": false,
            "adjuntos": [{"parte":"2","nombre":"presupuesto.pdf","tipo":"application/pdf"}],
            "message_id": "<b@x>", "referencias": ["<a@x>", "<b@x>"],
            "responder_a": "ana@ejemplo.com", "nombre": "Ana"
        }"#;
        let abierto: Abierto = serde_json::from_str(json).unwrap();

        assert_eq!(abierto.adjuntos[0].nombre, "presupuesto.pdf");
        assert_eq!(abierto.adjuntos[0].parte, "2");
        assert_eq!(abierto.responder_a, "ana@ejemplo.com");
        assert_eq!(abierto.referencias, vec!["<a@x>", "<b@x>"]);
    }

    /// El borrador viaja sin el `De`: lo pone el servicio con la dirección de
    /// la cuenta. Que lo eligiera la ventana permitiría mandar desde una
    /// dirección que no es la que autentica.
    #[test]
    fn el_borrador_no_lleva_el_remitente() {
        let borrador = Borrador {
            para: vec!["juan@otro.com".into()],
            asunto: "Hola".into(),
            cuerpo: "Buenas.".into(),
            ..Default::default()
        };

        let json = serde_json::to_value(&borrador).unwrap();
        assert!(json.get("de").is_none(), "{json}");
        assert!(json.get("nombre").is_none(), "{json}");
    }

    /// Una cuenta sin los campos opcionales no puede tirar la lista entera: el
    /// sincronizador puede ser de una versión anterior a ésta.
    #[test]
    fn faltando_un_campo_opcional_la_cuenta_igual_se_lee() {
        let json = r#"[{"account_id":"a","display_name":"Trabajo"}]"#;
        let cuentas: Vec<Cuenta> = serde_json::from_str(json).unwrap();
        assert_eq!(cuentas[0].sin_leer, 0);
        assert_eq!(cuentas[0].error, "");
    }

    // ── Lo que manda el servicio en vivo ─────────────────────────────────────

    /// **El arreglo de #66.** El servicio manda el HTML ya saneado en
    /// `con_formato`; `Abierto` no tenía ese campo, y lo que no está en el tipo
    /// se descarta al leer: la vista con formato no aparecía nunca. Se lee la
    /// respuesta tal como la manda `vasak-accounts-sync` y se vuelve a escribir,
    /// que es el viaje que hace hasta la ventana.
    #[test]
    fn el_html_saneado_del_servicio_llega_a_la_ventana() {
        let respuesta = r#"{
            "texto": "Hola", "recortado": false,
            "adjuntos": [{"parte":"2","nombre":"x.pdf","tipo":"application/pdf"}],
            "con_formato": {"html":"<p>Hola</p>","imagenes_bloqueadas":1,"recortado":false},
            "message_id": "<a@b>", "referencias": ["<a@b>"],
            "responder_a": "ana@x.com", "nombre": "Ana"
        }"#;
        let abierto: Abierto = serde_json::from_str(respuesta).unwrap();

        let a_la_ventana = serde_json::to_value(&abierto).unwrap();
        assert_eq!(
            a_la_ventana["con_formato"],
            serde_json::json!({"html":"<p>Hola</p>","imagenes_bloqueadas":1,"recortado":false}),
            "{a_la_ventana}"
        );
    }

    /// Sin HTML el servicio manda `con_formato: null`, y uno de una versión
    /// anterior no lo manda: las dos cosas se leen como «sin formato».
    #[test]
    fn un_mensaje_sin_html_se_lee_sin_formato() {
        let con_null = r#"{"texto":"Hola","recortado":false,"adjuntos":[],"con_formato":null}"#;
        let sin_clave = r#"{"texto":"Hola","recortado":false,"adjuntos":[]}"#;

        assert_eq!(
            serde_json::from_str::<Abierto>(con_null)
                .unwrap()
                .con_formato,
            None
        );
        assert_eq!(
            serde_json::from_str::<Abierto>(sin_clave)
                .unwrap()
                .con_formato,
            None
        );
    }

    /// La lista en vivo no trae `store_id`: si el campo fuera obligatorio, la
    /// lista del servicio dejaría de leerse entera y la ventana se quedaría sin
    /// correo justo cuando el almacén no lo tiene.
    #[test]
    fn la_lista_en_vivo_se_lee_aunque_no_traiga_el_numero_del_almacen() {
        let json = r#"[{
            "uid": 42, "de": "Ana", "direccion": "ana@x.com", "asunto": "Hola",
            "fecha": "", "sin_leer": true, "con_adjuntos": false
        }]"#;
        let lista: Vec<Resumen> = serde_json::from_str(json).unwrap();

        assert_eq!(lista[0].uid, 42);
        assert_eq!(lista[0].store_id, None);
    }

    // ── Lo que guarda el almacén del sistema ─────────────────────────────────

    #[test]
    fn el_rol_del_almacen_se_traduce_al_uso_de_la_ventana() {
        assert_eq!(usage_for_role("inbox"), "entrada");
        assert_eq!(usage_for_role("sent"), "enviados");
        assert_eq!(usage_for_role("drafts"), "borradores");
        assert_eq!(usage_for_role("trash"), "papelera");
        assert_eq!(usage_for_role("junk"), "spam");
        assert_eq!(usage_for_role("archive"), "archivo");
        assert_eq!(usage_for_role("other"), "ninguno");
        assert_eq!(usage_for_role(""), "ninguno");
        // Los roles van en minúsculas: uno que no se conoce es «ninguno», no
        // una carpeta especial adivinada.
        assert_eq!(usage_for_role("Inbox"), "ninguno");
    }

    #[test]
    fn el_remitente_se_separa_en_nombre_y_direccion() {
        assert_eq!(
            split_sender("Ana Pérez <ana@ejemplo.com>"),
            ("Ana Pérez".into(), "ana@ejemplo.com".into())
        );
        assert_eq!(
            split_sender("\"Pérez, Ana\" <ana@ejemplo.com>"),
            ("Pérez, Ana".into(), "ana@ejemplo.com".into())
        );
        assert_eq!(
            split_sender("  Ana   <  ana@ejemplo.com >  "),
            ("Ana".into(), "ana@ejemplo.com".into())
        );
    }

    /// Sin nombre, la fila muestra la dirección en los dos lugares: un nombre
    /// vacío dejaría la fila sin remitente.
    #[test]
    fn sin_nombre_el_remitente_es_su_direccion() {
        assert_eq!(
            split_sender("<ana@ejemplo.com>"),
            ("ana@ejemplo.com".into(), "ana@ejemplo.com".into())
        );
        assert_eq!(
            split_sender("\"\" <ana@ejemplo.com>"),
            ("ana@ejemplo.com".into(), "ana@ejemplo.com".into())
        );
        assert_eq!(
            split_sender("ana@ejemplo.com"),
            ("ana@ejemplo.com".into(), "ana@ejemplo.com".into())
        );
    }

    /// El fraude que la lista existe para mostrar: un nombre que parece una
    /// dirección. La dirección de verdad es la de los ángulos, no la del
    /// nombre.
    #[test]
    fn un_nombre_que_parece_direccion_no_tapa_la_direccion_de_verdad() {
        let (nombre, direccion) = split_sender("soporte@banco.com <ladron@otro.net>");
        assert_eq!(nombre, "soporte@banco.com");
        assert_eq!(direccion, "ladron@otro.net");
    }

    #[test]
    fn la_fecha_del_almacen_sale_en_iso_8601() {
        assert_eq!(iso_date(1_789_396_200), "2026-09-14T14:30:00+00:00");
        assert_eq!(iso_date(1), "1970-01-01T00:00:01+00:00");
    }

    /// `0` es lo que guarda el almacén cuando no entendió la fecha. Mostrar
    /// «1 de enero de 1970» sería inventar una fecha.
    #[test]
    fn sin_fecha_en_el_almacen_la_fecha_queda_vacia() {
        assert_eq!(iso_date(0), "");
        assert_eq!(iso_date(-1), "");
        // Y una fuera de rango tampoco revienta.
        assert_eq!(iso_date(i64::MAX), "");
    }

    fn guardada(id: i64, name: &str) -> StoredMailbox {
        StoredMailbox {
            id,
            name: name.into(),
            display_name: name.into(),
            role: String::new(),
        }
    }

    #[test]
    fn la_casilla_se_busca_por_su_nombre_exacto() {
        let guardadas = [
            guardada(1, "INBOX"),
            guardada(2, "Enviados"),
            guardada(3, "enviados"),
        ];

        assert_eq!(
            find_stored_mailbox(&guardadas, "Enviados").map(|c| c.id),
            Some(2)
        );
        assert_eq!(
            find_stored_mailbox(&guardadas, "enviados").map(|c| c.id),
            Some(3)
        );
        assert!(find_stored_mailbox(&guardadas, "Papelera").is_none());
    }

    /// `INBOX` se escribe como se quiera (RFC 3501); las demás carpetas no: un
    /// servidor puede tener «Enviados» y «enviados» y son dos.
    #[test]
    fn la_entrada_se_encuentra_sin_mirar_mayusculas_y_las_demas_no() {
        let guardadas = [guardada(1, "Inbox"), guardada(2, "Enviados")];

        assert_eq!(
            find_stored_mailbox(&guardadas, "INBOX").map(|c| c.id),
            Some(1)
        );
        assert_eq!(
            find_stored_mailbox(&guardadas, "inbox").map(|c| c.id),
            Some(1)
        );
        assert!(find_stored_mailbox(&guardadas, "ENVIADOS").is_none());
    }

    /// Una página de `ListMessages` como la escribe `vasak-accounts`
    /// (`sync/src/store/email_read.rs`, `Page<MessageSummary>`), con todos sus
    /// campos aunque se usen pocos: si alguno de los que se usan cambiara de
    /// nombre de un lado, la lista caería al servidor sin decir nada.
    const PAGINA_DEL_ALMACEN: &str = r#"{
        "items": [{
            "id": 41, "mailbox_id": 3, "mailbox_name": "INBOX", "uid": 7,
            "message_id": "<m@x>", "from_addr": "Ana <ana@x.com>",
            "to_addrs": "yo@x.com", "cc_addrs": "", "reply_to": null,
            "subject": "Hola", "date_ts": 1789396200,
            "flags_seen": false, "flags_answered": false, "flags_flagged": false,
            "flags_draft": false, "flags_deleted": false,
            "has_attachments": true, "size": 1234
        }, {
            "id": 42, "mailbox_id": 3, "mailbox_name": "INBOX", "uid": 4294967296,
            "message_id": null, "from_addr": "x@x.com",
            "to_addrs": "", "cc_addrs": "", "reply_to": null,
            "subject": "", "date_ts": 0,
            "flags_seen": true, "flags_answered": false, "flags_flagged": false,
            "flags_draft": false, "flags_deleted": false,
            "has_attachments": false, "size": 1
        }],
        "next_cursor": "MTc4OTM5NjIwMDo0MQ"
    }"#;

    #[test]
    fn la_pagina_del_almacen_se_lee_con_la_forma_que_tiene() {
        let pagina: StoredPage = serde_json::from_str(PAGINA_DEL_ALMACEN).unwrap();
        assert_eq!(pagina.items.len(), 2);

        // La última página no trae `next_cursor` (se omite al serializar).
        let ultima: StoredPage = serde_json::from_str(r#"{"items":[]}"#).unwrap();
        assert!(ultima.items.is_empty());
    }

    #[test]
    fn un_mensaje_del_almacen_se_muestra_como_uno_en_vivo() {
        let pagina: StoredPage = serde_json::from_str(PAGINA_DEL_ALMACEN).unwrap();
        let resumen = summary_from_store(pagina.items[0].clone()).unwrap();

        assert_eq!(
            resumen,
            Resumen {
                uid: 7,
                de: "Ana".into(),
                direccion: "ana@x.com".into(),
                asunto: "Hola".into(),
                fecha: "2026-09-14T14:30:00+00:00".into(),
                sin_leer: true,
                con_adjuntos: true,
                store_id: Some(41),
            }
        );
        // Leído en el almacén es «no sin leer» en la ventana.
        let leido = summary_from_store(pagina.items[1].clone().tap_uid(9)).unwrap();
        assert!(!leido.sin_leer);
        assert_eq!(leido.fecha, "");
    }

    /// La ventana y el servidor hablan de `uid` de 32 bits (RFC 3501); uno que
    /// no entra no se puede abrir ni marcar en vivo, así que no se lista en vez
    /// de listarse con otro número.
    #[test]
    fn un_uid_que_no_entra_en_32_bits_no_se_lista() {
        let pagina: StoredPage = serde_json::from_str(PAGINA_DEL_ALMACEN).unwrap();
        assert!(summary_from_store(pagina.items[1].clone()).is_none());

        let tope = summary_from_store(pagina.items[0].clone().tap_uid(u64::from(u32::MAX)));
        assert_eq!(tope.map(|r| r.uid), Some(u32::MAX));
    }

    impl StoredSummary {
        fn tap_uid(mut self, uid: u64) -> Self {
            self.uid = uid;
            self
        }
    }

    /// `ListMailboxes` del almacén (`Vec<MailboxSummary>`).
    #[test]
    fn las_casillas_del_almacen_se_leen_con_la_forma_que_tienen() {
        let json = r#"[
            {"id":1,"name":"INBOX","display_name":"Entrada","role":"inbox"},
            {"id":2,"name":"[Gmail]/Enviados","display_name":"Enviados","role":"sent"}
        ]"#;
        let casillas: Vec<StoredMailbox> = serde_json::from_str(json).unwrap();

        assert_eq!(casillas[1].id, 2);
        assert_eq!(casillas[1].name, "[Gmail]/Enviados");
        assert_eq!(casillas[1].display_name, "Enviados");
        assert_eq!(usage_for_role(&casillas[1].role), "enviados");
    }

    /// `GetMessage` del almacén (`Option<MessageFull>`), entero.
    fn mensaje_del_almacen(cambios: serde_json::Value) -> StoredMessage {
        let mut json = serde_json::json!({
            "id": 41, "mailbox_id": 3, "mailbox_name": "INBOX", "uid": 7,
            "message_id": "<m@x>", "from_addr": "Ana Pérez <ana@x.com>",
            "to_addrs": "yo@x.com", "cc_addrs": "", "bcc_addrs": "",
            "reply_to": null, "subject": "Hola", "date_ts": 1789396200,
            "flags_seen": true, "flags_answered": false, "flags_flagged": false,
            "flags_draft": false, "flags_deleted": false,
            "has_attachments": true, "size": 1234,
            "text_body": "Hola, ¿cómo va?", "html_body": "<p>Hola</p>",
            "truncated": false,
            "attachments": [
                {"part_number":"2","name":"x.pdf","content_type":"application/pdf",
                 "size":10,"inline":false,"content_id":null},
                {"part_number":"3","name":null,"content_type":"image/png",
                 "size":10,"inline":true,"content_id":"<img@x>"}
            ],
            "flags": ["$Etiqueta"]
        });
        for (clave, valor) in cambios.as_object().unwrap() {
            json[clave] = valor.clone();
        }
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn el_mensaje_del_almacen_se_lee_con_la_forma_que_tiene() {
        let json = serde_json::to_string(&serde_json::json!(null)).unwrap();
        // Un id que no existe: el almacén contesta `null`.
        assert!(serde_json::from_str::<Option<StoredMessage>>(&json)
            .unwrap()
            .is_none());

        let m = mensaje_del_almacen(serde_json::json!({}));
        assert_eq!(m.attachments.len(), 2);
        assert_eq!(m.text_body.as_deref(), Some("Hola, ¿cómo va?"));
    }

    #[test]
    fn un_mensaje_del_almacen_se_abre_como_uno_en_vivo() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({}))).unwrap();

        assert_eq!(abierto.texto, "Hola, ¿cómo va?");
        assert!(!abierto.recortado);
        assert_eq!(abierto.nombre, "Ana Pérez");
        assert_eq!(abierto.message_id, "<m@x>");
        assert_eq!(
            abierto.con_formato,
            Some(Sanitized {
                html: "<p>Hola</p>".into(),
                imagenes_bloqueadas: 0,
                recortado: false,
            })
        );
    }

    /// Sin `Reply-To` la respuesta va al remitente, **a su dirección** y no al
    /// texto con el nombre: lo que se escribe en el «Para».
    #[test]
    fn sin_reply_to_se_responde_a_la_direccion_del_remitente() {
        let nulo =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"reply_to": null}))).unwrap();
        assert_eq!(nulo.responder_a, "ana@x.com");

        let vacio =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"reply_to": "  "}))).unwrap();
        assert_eq!(vacio.responder_a, "ana@x.com");

        let con = opened_from_store(mensaje_del_almacen(
            serde_json::json!({"reply_to": "Lista <lista@x.org>"}),
        ))
        .unwrap();
        assert_eq!(con.responder_a, "lista@x.org");
    }

    /// El almacén guarda la lista del mensaje antes de tener su cuerpo. Sin
    /// texto no hay qué mostrar: `None` hace que se vaya a buscar al servidor,
    /// en vez de abrir un mensaje en blanco.
    #[test]
    fn sin_cuerpo_guardado_el_mensaje_se_pide_al_servidor() {
        let sin_cuerpo =
            mensaje_del_almacen(serde_json::json!({"text_body": null, "html_body": null}));
        assert!(opened_from_store(sin_cuerpo).is_none());

        // Aunque tenga HTML: la vista de texto es la que siempre tiene que
        // poder mostrarse.
        let solo_html = mensaje_del_almacen(serde_json::json!({"text_body": null}));
        assert!(opened_from_store(solo_html).is_none());
    }

    #[test]
    fn sin_html_guardado_el_mensaje_se_abre_sin_formato() {
        let abierto =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"html_body": null}))).unwrap();
        assert_eq!(abierto.con_formato, None);
        assert_eq!(abierto.texto, "Hola, ¿cómo va?");
    }

    /// El recorte se dice en el texto y en el formato: los dos vienen del mismo
    /// cuerpo cortado.
    #[test]
    fn un_mensaje_recortado_en_el_almacen_se_dice_recortado() {
        let abierto =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"truncated": true}))).unwrap();
        assert!(abierto.recortado);
        assert!(abierto.con_formato.unwrap().recortado);
    }

    /// Un adjunto sin nombre se nombra igual: sin nombre no se puede mostrar en
    /// la lista ni guardar, y quien lee no se entera de que estaba.
    #[test]
    fn los_adjuntos_del_almacen_llegan_con_parte_tipo_y_nombre() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({}))).unwrap();

        assert_eq!(
            abierto.adjuntos,
            vec![
                Adjunto {
                    parte: "2".into(),
                    nombre: "x.pdf".into(),
                    tipo: "application/pdf".into(),
                },
                Adjunto {
                    parte: "3".into(),
                    nombre: "adjunto-3".into(),
                    tipo: "image/png".into(),
                },
            ]
        );
    }

    // ── S/MIME ───────────────────────────────────────────────────────────────

    /// El estado S/MIME que guardó el servicio llega a la ventana tal cual, y
    /// sin que `valid` se pierda ni se invente.
    #[test]
    fn el_estado_smime_del_almacen_llega_a_la_ventana() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "smime": {"valid": false, "signer": "ana@x.com", "encryption": "opened"}
        })))
        .unwrap();

        assert_eq!(
            abierto.smime,
            Some(SmimeStatus {
                valid: false,
                signer: Some("ana@x.com".into()),
                encryption: Some(Encryption::Opened),
            })
        );
        let a_la_ventana = serde_json::to_value(&abierto).unwrap();
        assert_eq!(
            a_la_ventana["smime"],
            serde_json::json!({"valid": false, "signer": "ana@x.com", "encryption": "opened"}),
            "{a_la_ventana}"
        );
    }

    /// Un mensaje que no venía ni firmado ni cifrado queda con `smime: None`, y
    /// a la ventana le llega `null`: no hay distintivos que dibujar.
    #[test]
    fn un_mensaje_sin_smime_se_abre_sin_estado() {
        let sin_clave = opened_from_store(mensaje_del_almacen(serde_json::json!({}))).unwrap();
        let con_null =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"smime": null}))).unwrap();

        assert_eq!(sin_clave.smime, None);
        assert_eq!(con_null.smime, None);
        assert!(serde_json::to_value(&sin_clave).unwrap()["smime"].is_null());
    }

    /// Un valor de `encryption` que el servicio agregue mañana no puede tirar la
    /// apertura de **todos** los mensajes: serde falla la fila entera con una
    /// variante desconocida. Se lee como `Other`, que la ventana trata como «no
    /// se pudo abrir».
    #[test]
    fn un_cifrado_que_no_conocemos_se_lee_como_other() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "smime": {"signer": null, "encryption": "pgp-futuro"}
        })))
        .unwrap();

        let smime = abierto.smime.unwrap();
        assert_eq!(smime.encryption, Some(Encryption::Other));
        assert_eq!(smime.signer, None);
        assert!(!smime.valid);
    }

    #[test]
    fn los_estados_de_cifrado_conocidos_se_leen_y_viajan_en_snake_case() {
        for (cable, esperado) in [
            ("opened", Encryption::Opened),
            ("unavailable", Encryption::Unavailable),
            ("other", Encryption::Other),
        ] {
            let leido: SmimeStatus =
                serde_json::from_value(serde_json::json!({"encryption": cable})).unwrap();
            assert_eq!(leido.encryption, Some(esperado), "{cable}");
            assert_eq!(
                serde_json::to_value(esperado).unwrap(),
                serde_json::json!(cable)
            );
        }
    }

    /// Un servicio de una versión anterior, o uno que manda sólo una parte, no
    /// rompe la lectura: lo que falta es «no firmado, no cifrado, no válido».
    #[test]
    fn el_estado_smime_con_campos_faltantes_se_lee_con_los_valores_por_omision() {
        let vacio: SmimeStatus = serde_json::from_str("{}").unwrap();
        assert_eq!(vacio, SmimeStatus::default());

        let solo_cifrado: SmimeStatus =
            serde_json::from_str(r#"{"encryption":"unavailable"}"#).unwrap();
        assert_eq!(solo_cifrado.encryption, Some(Encryption::Unavailable));
        assert_eq!(solo_cifrado.signer, None);
    }

    /// `valid` no se descarta al leer: la ventana lo recibe aunque no lo use
    /// para afirmar nada (ver `tools/smime.ts`).
    #[test]
    fn el_estado_smime_conserva_valid_de_ida_y_vuelta() {
        let json = serde_json::json!({"valid": true, "signer": "ana@x.com", "encryption": null});
        let leido: SmimeStatus = serde_json::from_value(json.clone()).unwrap();

        assert!(leido.valid);
        assert_eq!(serde_json::to_value(&leido).unwrap(), json);
    }

    /// La lectura en vivo no verifica ni descifra: su respuesta no trae `smime`
    /// y el mensaje abierto queda sin estado, en vez de fallar.
    #[test]
    fn la_lectura_en_vivo_no_trae_estado_smime() {
        let respuesta = r#"{"texto":"Hola","recortado":false,"adjuntos":[]}"#;
        let abierto: Abierto = serde_json::from_str(respuesta).unwrap();

        assert_eq!(abierto.smime, None);
    }

    // ── Autenticación del remitente (SPF/DKIM/DMARC) ─────────────────────────

    /// Lo que el servidor de la persona informó llega a la ventana tal cual, en
    /// minúsculas, para que `describeAutenticacion` lo traduzca.
    #[test]
    fn la_autenticacion_del_almacen_llega_a_la_ventana() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "authentication": {"spf": "pass", "dkim": "pass", "dmarc": "pass"}
        })))
        .unwrap();

        assert_eq!(
            abierto.authentication,
            Some(AuthResults {
                authserv_id: None,
                spf: Some(AuthResult::Pass),
                dkim: Some(AuthResult::Pass),
                dmarc: Some(AuthResult::Pass),
            })
        );
        let a_la_ventana = serde_json::to_value(&abierto).unwrap();
        assert_eq!(
            a_la_ventana["authentication"],
            serde_json::json!({"spf": "pass", "dkim": "pass", "dmarc": "pass"}),
            "{a_la_ventana}"
        );
    }

    /// El `authserv-id` observado se conserva tal cual (sin pasar a minúsculas):
    /// es lo que la ventana coteja contra el de confianza. vasak-mail#101.
    #[test]
    fn el_authserv_id_del_almacen_llega_a_la_ventana() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "authentication": {"authserv_id": "MX.Google.com", "dmarc": "pass"}
        })))
        .unwrap();

        let auth = abierto.authentication.unwrap();
        assert_eq!(auth.authserv_id.as_deref(), Some("MX.Google.com"));
        assert_eq!(auth.dmarc, Some(AuthResult::Pass));
    }

    /// Un almacén que no trae `authserv_id` no rompe la apertura: queda en `None`.
    #[test]
    fn sin_authserv_id_en_el_almacen_queda_en_none() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "authentication": {"spf": "pass", "dkim": "pass", "dmarc": "pass"}
        })))
        .unwrap();

        assert_eq!(abierto.authentication.unwrap().authserv_id, None);
    }

    /// Un `Abierto` sin el campo (la lectura en vivo) se deserializa con el
    /// `authserv-id` de confianza vacío: no configurado, y entonces no se afirma.
    #[test]
    fn un_abierto_sin_authserv_id_de_confianza_lo_deja_vacio() {
        let mut json = serde_json::to_value(Abierto {
            trusted_authserv_id: "mx.google.com".into(),
            ..Abierto::default()
        })
        .unwrap();
        json.as_object_mut().unwrap().remove("trusted_authserv_id");
        let abierto: Abierto = serde_json::from_value(json).unwrap();
        assert_eq!(abierto.trusted_authserv_id, "");
        assert!(abierto.authentication.is_none());
    }

    /// Sin cabecera de confianza, `authentication` queda en `None` y a la
    /// ventana le llega `null`: no hay distintivo ni aviso.
    #[test]
    fn un_mensaje_sin_autenticacion_se_abre_sin_ella() {
        let sin_clave = opened_from_store(mensaje_del_almacen(serde_json::json!({}))).unwrap();
        let con_null = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "authentication": null
        })))
        .unwrap();

        assert_eq!(sin_clave.authentication, None);
        assert_eq!(con_null.authentication, None);
        assert!(serde_json::to_value(&sin_clave).unwrap()["authentication"].is_null());
    }

    /// Un método que falta queda en `None`, y un resultado que el servicio
    /// agregue mañana cae en `Other` en vez de tirar la apertura del mensaje.
    #[test]
    fn un_resultado_de_autenticacion_desconocido_se_lee_como_other() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "authentication": {"spf": "fail", "dmarc": "resultado-futuro"}
        })))
        .unwrap();

        let auth = abierto.authentication.unwrap();
        assert_eq!(auth.spf, Some(AuthResult::Fail));
        assert_eq!(auth.dkim, None);
        assert_eq!(auth.dmarc, Some(AuthResult::Other));
    }

    /// La lectura en vivo no trae autenticación: el mensaje queda sin ella.
    #[test]
    fn la_lectura_en_vivo_no_trae_autenticacion() {
        let respuesta = r#"{"texto":"Hola","recortado":false,"adjuntos":[]}"#;
        let abierto: Abierto = serde_json::from_str(respuesta).unwrap();

        assert_eq!(abierto.authentication, None);
    }

    /// Pedir firmar viaja como `firmar: true`, el nombre que espera el servicio,
    /// y no como `sign`.
    #[test]
    fn el_borrador_que_se_firma_serializa_firmar_true() {
        let borrador = Borrador {
            para: vec!["juan@otro.com".into()],
            sign: true,
            ..Default::default()
        };

        let json = serde_json::to_value(&borrador).unwrap();
        assert_eq!(json["firmar"], serde_json::json!(true), "{json}");
        assert!(json.get("sign").is_none(), "{json}");
    }

    /// Sin pedirlo, el campo **no se serializa**: la cola vieja se reescribe
    /// idéntica y un servicio anterior que no conoce `firmar` no lo ve.
    #[test]
    fn el_borrador_sin_firmar_no_serializa_el_campo() {
        let borrador = Borrador {
            para: vec!["juan@otro.com".into()],
            ..Default::default()
        };

        let json = serde_json::to_value(&borrador).unwrap();
        assert!(json.get("firmar").is_none(), "{json}");
        assert!(json.get("sign").is_none(), "{json}");
    }

    /// La forma legacy —sin el campo— se lee con `sign: false` y se vuelve a
    /// escribir idéntica.
    #[test]
    fn el_borrador_legacy_sin_firmar_queda_identico_de_ida_y_vuelta() {
        let legacy = serde_json::json!({
            "para": ["juan@otro.com"], "cc": [], "asunto": "Hola", "cuerpo": "Buenas.",
            "en_respuesta_a": "", "referencias": []
        });
        let borrador: Borrador = serde_json::from_value(legacy.clone()).unwrap();

        assert!(!borrador.sign);
        assert_eq!(serde_json::to_value(&borrador).unwrap(), legacy);
    }

    /// Lo que manda la ventana: `firmar: true` se lee, `firmar: false` se
    /// lee y no se escribe, y la ida y vuelta de uno firmado lo conserva.
    #[test]
    fn el_borrador_conserva_firmar_de_ida_y_vuelta() {
        let firmado: Borrador =
            serde_json::from_str(r#"{"para":["a@x.com"],"firmar":true}"#).unwrap();
        assert!(firmado.sign);
        let reescrito = serde_json::to_string(&firmado).unwrap();
        assert!(reescrito.contains(r#""firmar":true"#), "{reescrito}");
        assert_eq!(
            serde_json::from_str::<Borrador>(&reescrito).unwrap(),
            firmado
        );

        let apagado: Borrador =
            serde_json::from_str(r#"{"para":["a@x.com"],"firmar":false}"#).unwrap();
        assert!(!apagado.sign);
        assert!(!serde_json::to_string(&apagado).unwrap().contains("firmar"));
    }

    // ── OpenPGP ──────────────────────────────────────────────────────────────

    #[test]
    fn el_estado_pgp_del_almacen_llega_a_la_ventana() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "pgp": {"signature": "known", "signer": "AAAA BBBB", "encryption": "opened"}
        })))
        .unwrap();

        assert_eq!(
            abierto.pgp,
            Some(PgpStatus {
                signature: Some("known".into()),
                signer: Some("AAAA BBBB".into()),
                encryption: Some(Encryption::Opened),
            })
        );
        assert_eq!(
            serde_json::to_value(&abierto).unwrap()["pgp"],
            serde_json::json!({"signature": "known", "signer": "AAAA BBBB", "encryption": "opened"})
        );
    }

    #[test]
    fn un_mensaje_sin_pgp_se_abre_sin_estado() {
        let sin_clave = opened_from_store(mensaje_del_almacen(serde_json::json!({}))).unwrap();
        let con_null =
            opened_from_store(mensaje_del_almacen(serde_json::json!({"pgp": null}))).unwrap();

        assert_eq!(sin_clave.pgp, None);
        assert_eq!(con_null.pgp, None);
        assert!(serde_json::to_value(&sin_clave).unwrap()["pgp"].is_null());
    }

    /// Un valor nuevo de `signature` o de `encryption` no tira la apertura: la
    /// firma viaja tal cual (la ventana la lee como no verificable) y el cifrado
    /// se lee como `Other`.
    #[test]
    fn un_estado_pgp_que_no_conocemos_no_rompe_la_apertura() {
        let abierto = opened_from_store(mensaje_del_almacen(serde_json::json!({
            "pgp": {"signature": "futuro", "signer": null, "encryption": "otro-metodo"}
        })))
        .unwrap();

        let pgp = abierto.pgp.unwrap();
        assert_eq!(pgp.signature.as_deref(), Some("futuro"));
        assert_eq!(pgp.encryption, Some(Encryption::Other));
        assert_eq!(pgp.signer, None);
    }

    #[test]
    fn la_lectura_en_vivo_no_trae_estado_pgp() {
        let abierto: Abierto =
            serde_json::from_str(r#"{"texto":"Hola","recortado":false,"adjuntos":[]}"#).unwrap();

        assert_eq!(abierto.pgp, None);
        assert_eq!(
            serde_json::from_str::<PgpStatus>("{}").unwrap(),
            PgpStatus::default()
        );
    }

    /// `metodo_firma` sólo viaja cuando se pidió: la cola vieja y el envío con
    /// S/MIME quedan idénticos.
    #[test]
    fn el_borrador_serializa_metodo_firma_solo_si_esta() {
        let sin = Borrador {
            para: vec!["juan@otro.com".into()],
            ..Default::default()
        };
        assert!(serde_json::to_value(&sin)
            .unwrap()
            .get("metodo_firma")
            .is_none());

        let con = Borrador {
            sign_method: Some(SignMethod::Pgp),
            ..sin
        };
        let json = serde_json::to_value(&con).unwrap();
        assert_eq!(json["metodo_firma"], serde_json::json!("pgp"), "{json}");
        assert!(json.get("sign_method").is_none(), "{json}");
    }

    #[test]
    fn el_borrador_lee_metodo_firma_y_lo_conserva_de_ida_y_vuelta() {
        let leido: Borrador =
            serde_json::from_str(r#"{"para":["a@x.com"],"metodo_firma":"pgp"}"#).unwrap();
        assert_eq!(leido.sign_method, Some(SignMethod::Pgp));
        assert!(!leido.sign);

        let reescrito = serde_json::to_string(&leido).unwrap();
        assert!(reescrito.contains(r#""metodo_firma":"pgp""#), "{reescrito}");
        assert_eq!(serde_json::from_str::<Borrador>(&reescrito).unwrap(), leido);

        let legacy: Borrador = serde_json::from_str(r#"{"para":["a@x.com"]}"#).unwrap();
        assert_eq!(legacy.sign_method, None);
    }

    #[test]
    fn el_estado_pgp_de_la_identidad_se_lee_con_y_sin_clave() {
        let con: EstadoPgp = serde_json::from_str(
            r#"{"present":true,"fingerprint":"AAAA","uids":["Ana <ana@x.org>"]}"#,
        )
        .unwrap();
        assert!(con.present);
        assert_eq!(con.uids, vec!["Ana <ana@x.org>".to_string()]);

        let sin: EstadoPgp = serde_json::from_str(r#"{"present":false}"#).unwrap();
        assert_eq!(sin, EstadoPgp::default());
    }

    fn stored(uid: u64, mailbox: &str) -> StoredMessage {
        serde_json::from_value(serde_json::json!({
            "uid": uid, "mailbox_name": mailbox, "from_addr": "ana@x.com",
            "text_body": "Hola"
        }))
        .unwrap()
    }

    /// El número del almacén se reusa cuando corre la ventana de
    /// sincronización: un mensaje con otro UID o de otra casilla no se muestra
    /// bajo el encabezado del que se pidió.
    #[test]
    fn el_mensaje_guardado_tiene_que_ser_el_que_se_pidio() {
        assert!(is_requested(&stored(7, "INBOX"), "INBOX", 7));
        assert!(is_requested(&stored(7, "Inbox"), "INBOX", 7));
        assert!(is_requested(&stored(7, "Enviados"), "Enviados", 7));
        assert!(!is_requested(&stored(8, "INBOX"), "INBOX", 7));
        assert!(!is_requested(&stored(7, "Enviados"), "INBOX", 7));
        assert!(!is_requested(&stored(7, "enviados"), "Enviados", 7));
        // Una respuesta sin UID ni casilla —un almacén viejo— no es el pedido.
        let without: StoredMessage =
            serde_json::from_value(serde_json::json!({"from_addr": "a@x"})).unwrap();
        assert!(!is_requested(&without, "INBOX", 7));
    }

    /// Las imágenes que bloqueó el saneador se cuentan desde el HTML guardado:
    /// sin la cuenta, la ventana no ofrece traerlas.
    #[test]
    fn las_imagenes_bloqueadas_se_cuentan_del_html_guardado() {
        let html = r#"<p>Hola</p><img data-vsk-src="https://x/a.png"><img data-vsk-src="https://x/b.png">"#;
        assert_eq!(blocked_images(html), 2);
        assert_eq!(blocked_images("<p>sin imágenes</p>"), 0);
        let m: StoredMessage = serde_json::from_value(serde_json::json!({
            "uid": 1, "mailbox_name": "INBOX", "from_addr": "a@x",
            "text_body": "Hola", "html_body": html
        }))
        .unwrap();
        assert_eq!(
            opened_from_store(m)
                .unwrap()
                .con_formato
                .unwrap()
                .imagenes_bloqueadas,
            2
        );
    }

    /// Una casilla vacía en el almacén es una lista vacía, no «no está»: si
    /// no, cada vez que se abre una carpeta vacía se iría al servidor.
    #[test]
    fn una_casilla_vacia_en_el_almacen_es_una_lista_vacia() {
        assert_eq!(
            summaries_from_page(r#"{"items": [], "next_cursor": null}"#),
            Some(Vec::new())
        );
        assert_eq!(summaries_from_page("no es json"), None);
        let page = serde_json::json!({"items": [{
            "id": 9, "uid": 7, "from_addr": "Ana <ana@x.com>", "subject": "Hola",
            "date_ts": 0, "flags_seen": false, "has_attachments": false
        }]});
        let list = summaries_from_page(&page.to_string()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].store_id, Some(9));
        assert!(list[0].sin_leer);
    }
    // ── Los errores del plugin ─────────────────────────────────────────────

    #[test]
    fn el_error_del_almacen_lleva_el_metodo_y_el_nombre_de_dbus() {
        let error = StoreError::Store {
            name: Some("org.freedesktop.DBus.Error.AccessDenied".into()),
            message: "sin permiso".into(),
        };
        assert_eq!(
            describe("SendMessage", &error),
            "SendMessage: org.freedesktop.DBus.Error.AccessDenied: sin permiso"
        );
    }

    #[test]
    fn un_error_sin_nombre_de_dbus_lleva_el_metodo_y_el_texto_del_plugin() {
        let sin_nombre = StoreError::Store {
            name: None,
            message: "se cortó".into(),
        };
        assert_eq!(describe("MarkRead", &sin_nombre), "MarkRead: se cortó");
        assert_eq!(
            describe("ListOutbox", &StoreError::Impostor),
            format!("ListOutbox: {}", StoreError::Impostor)
        );
        assert_eq!(
            describe("GetMessage", &StoreError::NotRunning),
            format!("GetMessage: {}", StoreError::NotRunning)
        );
    }

    // ── Antes de que arranque el plugin ────────────────────────────────────

    /// Sin el cliente del plugin —antes de `use_store`— las llamadas fallan
    /// con un error que se entiende, sin entrar en pánico y sin ir al bus por
    /// otro lado. Ninguna prueba de este archivo llama a `use_store`: el
    /// cliente es uno por proceso y no se puede volver atrás.
    #[tokio::test]
    async fn sin_el_cliente_del_plugin_las_llamadas_fallan_limpio() {
        assert_eq!(
            store().err().as_deref(),
            Some("el cliente del almacén todavía no está listo")
        );
        assert_eq!(
            salientes().await.unwrap_err(),
            "el cliente del almacén todavía no está listo"
        );
        let descartado = descartar("1").await.unwrap_err();
        assert!(
            descartado.ends_with("el cliente del almacén todavía no está listo"),
            "{descartado}"
        );
    }

    // ── Qué señales se escuchan ────────────────────────────────────────────

    #[test]
    fn el_cambio_de_dueno_se_escucha_solo_del_bus_y_del_nombre_del_sincronizador() {
        let regla = owner_rule().unwrap();
        assert_eq!(regla.msg_type(), Some(zbus::message::Type::Signal));
        assert_eq!(
            regla.sender().map(|s| s.as_str()),
            Some("org.freedesktop.DBus")
        );
        assert_eq!(
            regla.interface().map(|i| i.as_str()),
            Some("org.freedesktop.DBus")
        );
        assert_eq!(regla.member().map(|m| m.as_str()), Some("NameOwnerChanged"));
        let args: Vec<_> = regla
            .args()
            .iter()
            .map(|(i, a)| (*i, a.as_str().to_string()))
            .collect();
        assert_eq!(args, [(0, SERVICIO.to_string())]);
    }

    use crate::test_bus::{self, PrivateBus};
    use futures_util::StreamExt;

    /// Cuánto se espera, como mucho, algo que tiene que pasar. Si se cumple,
    /// la prueba falla: no es una pausa.
    const DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

    /// El sincronizador de mentira: sólo toma el nombre y publica el objeto
    /// en vivo.
    struct Live;

    #[zbus::interface(name = "ar.net.vasak.os.AccountsSync")]
    impl Live {
        fn ping(&self) {}
    }

    /// Que el bus ya repartió todo lo que mandó `connection`: el bus atiende
    /// los mensajes de una conexión en orden, así que cuando contesta esto ya
    /// entregó lo anterior.
    async fn flushed(connection: &zbus::Connection) {
        zbus::fdo::DBusProxy::new(connection)
            .await
            .unwrap()
            .get_id()
            .await
            .unwrap();
    }

    async fn signal(connection: &zbus::Connection, path: &str, member: &str) {
        connection
            .emit_signal(None::<()>, path, INTERFAZ, member, &())
            .await
            .unwrap();
        flushed(connection).await;
    }

    #[tokio::test]
    async fn la_regla_en_vivo_es_del_dueno_comprobado_su_objeto_y_su_senal() {
        let _turno = test_bus::exclusive();
        let bus = PrivateBus::start();
        let dueno = bus.serve(RUTA, Live).await;
        let verified = test_bus::client(true)
            .verify_on(bus.connect().await)
            .await
            .unwrap();
        assert_eq!(
            verified.owner.as_str(),
            dueno.unique_name().unwrap().as_str()
        );

        let regla = live_rule(&verified, "OutboxChanged").unwrap();

        assert_eq!(regla.msg_type(), Some(zbus::message::Type::Signal));
        assert_eq!(
            regla.sender().map(|s| s.as_str()),
            Some(verified.owner.as_str())
        );
        assert!(
            matches!(
                regla.path_spec(),
                Some(zbus::match_rule::PathSpec::Path(path)) if path.as_str() == RUTA
            ),
            "{:?}",
            regla.path_spec()
        );
        assert_eq!(regla.interface().map(|i| i.as_str()), Some(INTERFAZ));
        assert_eq!(regla.member().map(|m| m.as_str()), Some("OutboxChanged"));
    }

    /// Cualquier programa de la sesión puede emitir una señal con la interfaz
    /// del sincronizador. Sólo la del dueño comprobado, en su objeto y con la
    /// señal pedida, despierta a la ventana.
    #[tokio::test]
    async fn solo_despierta_la_senal_del_dueno_comprobado() {
        let _turno = test_bus::exclusive();
        let bus = PrivateBus::start();
        let dueno = bus.serve(RUTA, Live).await;
        let oyente = bus.connect().await;
        let verified = test_bus::client(true)
            .verify_on(oyente.clone())
            .await
            .unwrap();
        let mut avisos = zbus::MessageStream::for_match_rule(
            live_rule(&verified, "MessagesChanged").unwrap(),
            &oyente,
            None,
        )
        .await
        .unwrap();

        let impostor = bus.connect().await;
        signal(&impostor, RUTA, "MessagesChanged").await;
        signal(&dueno, "/ar/net/vasak/os/Otro", "MessagesChanged").await;
        signal(&dueno, RUTA, "MailboxChanged").await;
        signal(&dueno, RUTA, "MessagesChanged").await;

        let aviso = tokio::time::timeout(DEADLINE, avisos.next())
            .await
            .expect("la señal del dueño no llegó")
            .unwrap()
            .unwrap();
        let header = aviso.header();
        assert_eq!(
            header.sender().map(|s| s.as_str()),
            Some(verified.owner.as_str())
        );
        assert_eq!(header.path().map(|p| p.as_str()), Some(RUTA));
        assert_eq!(header.member().map(|m| m.as_str()), Some("MessagesChanged"));
    }

    /// Cuando el sincronizador suelta el nombre llega el aviso del bus, y el
    /// de otro nombre que cambia de dueño no.
    #[tokio::test]
    async fn el_aviso_de_cambio_de_dueno_es_solo_el_del_sincronizador() {
        let _turno = test_bus::exclusive();
        let bus = PrivateBus::start();
        let dueno = bus.serve(RUTA, Live).await;
        let oyente = bus.connect().await;
        let mut avisos = zbus::MessageStream::for_match_rule(owner_rule().unwrap(), &oyente, None)
            .await
            .unwrap();

        let otro = bus.connect().await;
        otro.request_name("ar.net.vasak.os.Otro").await.unwrap();
        flushed(&otro).await;
        dueno.release_name(SERVICIO).await.unwrap();

        let aviso = tokio::time::timeout(DEADLINE, avisos.next())
            .await
            .expect("el aviso del cambio de dueño no llegó")
            .unwrap()
            .unwrap();
        let (nombre, antes, despues): (String, String, String) =
            aviso.body().deserialize().unwrap();
        assert_eq!(nombre, SERVICIO);
        assert_eq!(antes, dueno.unique_name().unwrap().as_str());
        assert_eq!(despues, "");
    }

    // ── Leer el correo del almacén, y el «no» al permiso ──────────────────────

    /// Un almacén de mentira que, según `mode`, tiene la casilla, no la tiene, o
    /// niega el permiso. Lo sirve el dueño comprobado en el objeto del almacén.
    #[derive(Clone)]
    struct FakeStore {
        mode: Arc<std::sync::Mutex<&'static str>>,
        /// Los DER que le llegaron a `AddSmimeTrustAnchor`.
        anclas_agregadas: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        /// Las huellas que le llegaron a `RemoveSmimeTrustAnchor`.
        anclas_quitadas: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[zbus::interface(name = "ar.net.vasak.os.AccountsStore")]
    impl FakeStore {
        async fn list_mailboxes(&self, _account_id: String) -> zbus::fdo::Result<String> {
            match *self.mode.lock().unwrap() {
                // El «no» de la persona: el permiso del almacén negado.
                "denied" => Err(zbus::fdo::Error::AccessDenied("sin permiso".into())),
                // Tiene la casilla de entrada.
                "hit" => Ok(
                    r#"[{"id":1,"name":"INBOX","display_name":"Entrada","role":"inbox"}]"#
                        .to_string(),
                ),
                // No tiene ninguna casilla: la ventana va al servidor.
                _ => Ok("[]".to_string()),
            }
        }

        async fn list_smime_trust_anchors(
            &self,
            _account_id: String,
        ) -> zbus::fdo::Result<Vec<(String, String, String)>> {
            Ok(vec![(
                HUELLA_PROPIA.to_string(),
                "CN=CA Interna".to_string(),
                "2030-01-01T00:00:00Z".to_string(),
            )])
        }

        async fn add_smime_trust_anchor(
            &self,
            _account_id: String,
            certificate: Vec<u8>,
        ) -> zbus::fdo::Result<bool> {
            if *self.mode.lock().unwrap() == "denied" {
                return Err(zbus::fdo::Error::AccessDenied("sin permiso".into()));
            }
            self.anclas_agregadas.lock().unwrap().push(certificate);
            Ok(true)
        }

        async fn remove_smime_trust_anchor(
            &self,
            _account_id: String,
            fingerprint: String,
        ) -> zbus::fdo::Result<bool> {
            if *self.mode.lock().unwrap() == "denied" {
                return Err(zbus::fdo::Error::AccessDenied("sin permiso".into()));
            }
            self.anclas_quitadas.lock().unwrap().push(fingerprint);
            Ok(true)
        }

        async fn list_messages(
            &self,
            _account_id: String,
            _mailbox_id: i64,
            _filter: String,
            _page: u32,
        ) -> zbus::fdo::Result<String> {
            Ok(r#"{"items":[{"id":10,"uid":7,"from_addr":"Ana <ana@ejemplo.com>","subject":"Del almacén","date_ts":0,"flags_seen":true,"has_attachments":false}]}"#.to_string())
        }
    }

    /// El servidor en vivo, para cuando el almacén no tiene la casilla. También
    /// hace de sincronizador para S/MIME: anota lo que le llega en
    /// `ImportSmimeIdentity` y contesta con el error que se le pida.
    #[derive(Clone, Default)]
    struct FakeSync {
        smime_calls: Arc<std::sync::Mutex<Vec<SmimeCall>>>,
        wrong_password: Arc<std::sync::atomic::AtomicBool>,
        removed: Arc<std::sync::Mutex<Vec<String>>>,
        pgp_calls: Arc<std::sync::Mutex<Vec<PgpCall>>>,
        pgp_wrong_password: Arc<std::sync::atomic::AtomicBool>,
        pgp_removed: Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[zbus::interface(name = "ar.net.vasak.os.AccountsSync")]
    impl FakeSync {
        async fn get_smime_identity(&self, account_id: String) -> String {
            match account_id.as_str() {
                "ana" => r#"{"present":true,"email":"ana@ejemplo.org","not_after":"2027-01-31T12:00:00Z"}"#,
                _ => r#"{"present":false}"#,
            }
            .to_string()
        }

        async fn remove_smime_identity(&self, account_id: String) {
            self.removed.lock().unwrap().push(account_id);
        }

        // `h` en el cable: zbus rechaza la llamada si el cliente no manda
        // `(s, h, h)`. Por cada fd anota si está sellado contra escritura y lo
        // que trae leído desde el principio.
        async fn import_smime_identity(
            &self,
            account_id: String,
            p12: zbus::zvariant::OwnedFd,
            password: zbus::zvariant::OwnedFd,
        ) -> Result<(), FakeSmimeError> {
            let mirar = |fd: zbus::zvariant::OwnedFd| {
                let fd = OwnedFd::from(fd);
                (
                    seals_of(&fd).contains(rustix::fs::SealFlags::WRITE),
                    contents_of(&fd),
                )
            };
            self.smime_calls.lock().unwrap().push(SmimeCall {
                account_id,
                p12: mirar(p12),
                password: mirar(password),
            });
            if self
                .wrong_password
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                return Err(FakeSmimeError::WrongPassword("no abre".into()));
            }
            Ok(())
        }

        async fn get_pgp_identity(&self, account_id: String) -> Result<String, FakeSmimeError> {
            match account_id.as_str() {
                "ana" => Ok(
                    r#"{"present":true,"fingerprint":"AAAA BBBB","uids":["Ana <ana@ejemplo.org>"]}"#
                        .to_string(),
                ),
                "mala" => Err(FakeSmimeError::WrongPassword("detalle largo".into())),
                "rota" => Ok("esto no es json".to_string()),
                _ => Ok(r#"{"present":false}"#.to_string()),
            }
        }

        async fn resolve_recipient_key(
            &self,
            account_id: String,
            address: String,
        ) -> Result<String, FakeSmimeError> {
            match (account_id.as_str(), address.as_str()) {
                ("ana", "lucia@ejemplo.org") => Ok(
                    r#"{"present":true,"source":"wkd","fingerprint":"CCCC DDDD","expired":false,"revoked":false}"#
                        .to_string(),
                ),
                ("ana", "vieja@ejemplo.org") => Ok(
                    r#"{"present":true,"source":"keyring","fingerprint":"EEEE","expired":true,"revoked":true}"#
                        .to_string(),
                ),
                (_, "mala@ejemplo.org") => Err(FakeSmimeError::WrongPassword("detalle largo".into())),
                (_, "rota@ejemplo.org") => Ok("esto no es json".to_string()),
                _ => Ok(r#"{"present":false}"#.to_string()),
            }
        }

        async fn remove_pgp_identity(&self, account_id: String) -> Result<(), FakeSmimeError> {
            if account_id == "mala" {
                return Err(FakeSmimeError::WrongPassword("detalle largo".into()));
            }
            self.pgp_removed.lock().unwrap().push(account_id);
            Ok(())
        }

        async fn import_pgp_identity(
            &self,
            account_id: String,
            key: zbus::zvariant::OwnedFd,
            passphrase: zbus::zvariant::OwnedFd,
        ) -> Result<(), FakeSmimeError> {
            let mirar = |fd: zbus::zvariant::OwnedFd| {
                let fd = OwnedFd::from(fd);
                (
                    seals_of(&fd).contains(rustix::fs::SealFlags::WRITE),
                    contents_of(&fd),
                )
            };
            self.pgp_calls.lock().unwrap().push(PgpCall {
                account_id,
                key: mirar(key),
                passphrase: mirar(passphrase),
            });
            if self
                .pgp_wrong_password
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                return Err(FakeSmimeError::WrongPassword("no abre".into()));
            }
            Ok(())
        }

        async fn list_messages(&self, _account_id: String, _casilla: String) -> String {
            r#"[{"uid":99,"de":"Servidor","direccion":"srv@ejemplo.com","asunto":"Del servidor","fecha":"2026-09-20T10:00:00Z","sin_leer":false,"con_adjuntos":false}]"#.to_string()
        }

        /// Contesta qué recibió, para ver que llegan los cuatro datos en orden.
        async fn move_message(
            &self,
            account_id: String,
            mailbox: String,
            uid: u32,
            destination: String,
        ) -> String {
            assert_eq!(
                (account_id.as_str(), mailbox.as_str(), uid),
                ("a", "INBOX", 7)
            );
            if destination == "Archivo" {
                "\"entero\"".into()
            } else {
                "\"sin_borrar_el_viejo\"".into()
            }
        }

        async fn delete_message(&self, account_id: String, mailbox: String, uid: u32) -> String {
            assert_eq!(
                (account_id.as_str(), mailbox.as_str(), uid),
                ("a", "INBOX", 7)
            );
            "\"entero\"".into()
        }

        // Posponer y seguimiento: contestan lo que el servicio de verdad —el
        // `MoveOutcome` o el texto del resultado, siempre JSON— para ver que el
        // cliente los arma y los lee bien.
        async fn snooze_message(
            &self,
            account_id: String,
            mailbox: String,
            uid: u32,
            return_at: i64,
        ) -> String {
            assert_eq!(
                (account_id.as_str(), mailbox.as_str(), uid, return_at),
                ("a", "INBOX", 7, 1000)
            );
            "\"entero\"".into()
        }

        async fn list_snoozed(&self, account_id: String) -> String {
            assert_eq!(account_id, "a");
            r#"[{"message_id":"<m1@x>","casilla_origen":"INBOX","uid":7,"uidvalidity":1,"volver_a":1000}]"#.into()
        }

        async fn cancel_snooze(&self, account_id: String, message_id: String) -> String {
            assert_eq!((account_id.as_str(), message_id.as_str()), ("a", "<m1@x>"));
            "\"devuelto\"".into()
        }

        async fn list_followups(&self, account_id: String) -> String {
            assert_eq!(account_id, "a");
            r#"[{"message_id":"<m2@x>","destinatarios":["ana@ejemplo.com"],"recordar_en":2000}]"#
                .into()
        }

        async fn cancel_followup(&self, account_id: String, message_id: String) -> String {
            assert_eq!((account_id.as_str(), message_id.as_str()), ("a", "<m2@x>"));
            "\"cancelado\"".into()
        }

        // Reglas de correo. ListRules devuelve el ConjuntoReglas entero (con
        // version/marca que la ventana ignora); CreateRule el id crudo (no entre
        // comillas, como el servicio); el resto no contesta.
        async fn list_rules(&self, account_id: String) -> String {
            assert_eq!(account_id, "a");
            r#"{"cuenta":"a","version":1,"marca_de_agua":{"uidvalidity":1,"uid_desde":100},"reglas":[{"id":"r1","nombre":"Banco","activa":true,"coincidencia":{"operador":"todas","condiciones":[{"campo":"de","prueba":"contiene","valor":"banco","negar":false}]},"acciones":["marcar_leido",{"mover_a":"Bancos"}],"detener":false}]}"#.into()
        }

        async fn create_rule(&self, account_id: String, _rule_json: String) -> String {
            assert_eq!(account_id, "a");
            "regla-nueva".into()
        }

        async fn update_rule(&self, account_id: String, _rule_json: String) {
            assert_eq!(account_id, "a");
        }

        async fn delete_rule(&self, account_id: String, rule_id: String) {
            assert_eq!((account_id.as_str(), rule_id.as_str()), ("a", "r1"));
        }

        async fn reorder_rules(&self, account_id: String, ids_json: String) {
            assert_eq!(account_id, "a");
            assert_eq!(ids_json, r#"["r2","r1"]"#);
        }
    }

    /// El camino de lectura del correo, de punta a punta por el cliente del
    /// almacén de verdad: del almacén si lo tiene, del servidor si no, y el
    /// estado «sin permiso» cuando la persona le dijo que no —sin caer al
    /// servidor por detrás—. Al final, la importación S/MIME por el mismo
    /// servidor ([`importar_por_el_bus`]).
    #[tokio::test]
    async fn mensajes_sale_del_almacen_cae_al_servidor_o_dice_sin_permiso() {
        let _turno = test_bus::exclusive();
        let bus = PrivateBus::start();
        let mode = Arc::new(std::sync::Mutex::new("hit"));
        // El dueño sirve el almacén y la interfaz en vivo en sus dos objetos, y
        // toma el nombre del sincronizador.
        let sync = FakeSync::default();
        let tienda = FakeStore {
            mode: mode.clone(),
            anclas_agregadas: Arc::default(),
            anclas_quitadas: Arc::default(),
        };
        let _dueno = zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at(tauri_plugin_vsk_store::client::PATH, tienda.clone())
            .unwrap()
            .serve_at(RUTA, sync.clone())
            .unwrap()
            .name(SERVICIO)
            .unwrap()
            .build()
            .await
            .unwrap();
        // El cliente global, que le cree al dueño comprobado. Es un `OnceLock`:
        // esta es la única prueba que lo fija, y nadie más lo lee.
        use_store(Arc::new(test_bus::client(true)));

        // Con la casilla en el almacén, el correo sale de ahí.
        *mode.lock().unwrap() = "hit";
        let desde_almacen = mensajes("a", "INBOX").await.unwrap();
        assert_eq!(desde_almacen.len(), 1);
        assert_eq!(desde_almacen[0].asunto, "Del almacén");
        assert_eq!(desde_almacen[0].store_id, Some(10));

        // Sin esa casilla en el almacén, la ventana va al servidor.
        *mode.lock().unwrap() = "miss";
        let desde_servidor = mensajes("a", "INBOX").await.unwrap();
        assert_eq!(desde_servidor.len(), 1);
        assert_eq!(desde_servidor[0].asunto, "Del servidor");

        // Mover y borrar van al sincronizador en vivo por los comandos, con lo
        // que contesta traducido a texto.
        assert_eq!(
            crate::comandos::move_message("a".into(), "INBOX".into(), 7, "Archivo".into()).await,
            Ok("entero".to_string())
        );
        assert_eq!(
            crate::comandos::move_message("a".into(), "INBOX".into(), 7, "Viejo".into()).await,
            Ok("sin_borrar_el_viejo".to_string())
        );
        assert_eq!(
            crate::comandos::delete_message("a".into(), "INBOX".into(), 7).await,
            Ok("entero".to_string())
        );

        // Posponer y seguimiento van por el mismo sincronizador en vivo. El
        // posponer traduce el `MoveOutcome`; las listas se parsean a sus structs;
        // cancelar devuelve el texto del resultado.
        assert_eq!(
            crate::comandos::snooze_message("a".into(), "INBOX".into(), 7, 1000).await,
            Ok("entero".to_string())
        );
        assert_eq!(
            crate::comandos::list_snoozed("a".into()).await,
            Ok(vec![Pospuesto {
                message_id: "<m1@x>".into(),
                casilla_origen: "INBOX".into(),
                uid: Some(7),
                uidvalidity: Some(1),
                volver_a: 1000,
            }])
        );
        assert_eq!(
            crate::comandos::cancel_snooze("a".into(), "<m1@x>".into()).await,
            Ok("devuelto".to_string())
        );
        assert_eq!(
            crate::comandos::list_followups("a".into()).await,
            Ok(vec![Seguimiento {
                message_id: "<m2@x>".into(),
                destinatarios: vec!["ana@ejemplo.com".into()],
                recordar_en: 2000,
            }])
        );
        assert_eq!(
            crate::comandos::cancel_followup("a".into(), "<m2@x>".into()).await,
            Ok("cancelado".to_string())
        );

        // Reglas: list parsea el ConjuntoReglas y devuelve sólo las reglas en
        // orden; create devuelve el id crudo; update/delete/reorder no contestan.
        assert_eq!(
            crate::comandos::list_rules("a".into()).await,
            Ok(vec![Regla {
                id: "r1".into(),
                name: "Banco".into(),
                active: true,
                matching: Coincidencia {
                    operator: Operador::All,
                    conditions: vec![Condicion {
                        field: Campo::From,
                        test: Prueba::Contains,
                        value: "banco".into(),
                        negate: false,
                    }],
                },
                actions: vec![Accion::MarkRead, Accion::MoveTo("Bancos".into())],
                stop: false,
            }])
        );
        assert_eq!(
            crate::comandos::create_rule("a".into(), "{}".into()).await,
            Ok("regla-nueva".to_string())
        );
        assert_eq!(
            crate::comandos::update_rule("a".into(), "{}".into()).await,
            Ok(())
        );
        assert_eq!(
            crate::comandos::delete_rule("a".into(), "r1".into()).await,
            Ok(())
        );
        assert_eq!(
            crate::comandos::reorder_rules("a".into(), vec!["r2".into(), "r1".into()]).await,
            Ok(())
        );

        // Con el «no» al almacén no se va al servidor: se dice «sin permiso».
        *mode.lock().unwrap() = "denied";
        assert_eq!(
            mensajes("a", "INBOX").await,
            Err(STORE_PERMISSION_DENIED.to_string())
        );

        // Y, por el mismo servidor, importar la identidad S/MIME y la OpenPGP.
        importar_por_el_bus(&sync).await;
        pgp_por_el_bus(&sync).await;
        clave_de_destinatario_por_el_bus().await;

        // Y las anclas de confianza S/MIME, contra el mismo almacén.
        anclas_por_el_bus(&mode, &tienda).await;
    }

    /// Una huella de ancla propia, la que devuelve `ListSmimeTrustAnchors`.
    const HUELLA_PROPIA: &str = "abababababababababababababababababababababababababababababababab";

    /// **De punta a punta por el bus**: listar, importar, desconfiar y confiar
    /// anclas S/MIME contra `AccountsStore`, incluido el «no» del permiso, que
    /// tiene que llegar como la marca y no como el texto de D-Bus.
    ///
    /// Cuelga de la prueba que levanta el bus por lo mismo que
    /// [`importar_por_el_bus`]: el cliente global es un `OnceLock`.
    ///
    /// No se cubre el camino feliz de `confiar_ancla_smime`: depende de qué lleve
    /// el catálogo embebido (hoy, nada). Se cubre el error.
    async fn anclas_por_el_bus(mode: &Arc<std::sync::Mutex<&'static str>>, tienda: &FakeStore) {
        use base64::Engine as _;

        const PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBbDCCARKgAwIBAgIUOk8s+Izmjvlkmv3WGUuMzIrYjPIwCgYIKoZIzj0EAwIw\nHDEaMBgGA1UEAwwRUmFpeiBkZSBqdWd1ZXRlIGEwHhcNMjYxMjIzMDAwODMxWhcN\nMzYxMjIwMDAwODMxWjAcMRowGAYDVQQDDBFSYWl6IGRlIGp1Z3VldGUgYTBZMBMG\nByqGSM49AgEGCCqGSM49AwEHA0IABIDSW8QtcuRVMrZPyw+sof6yiuyDPe3GQC+S\nt1AYE9ieCmPOwjiNR5lOUe9ZCQeKezzw5VsDXYz4U6hiLyBl3YujMjAwMB0GA1Ud\nDgQWBBQkBcaHoQf1/IuUS5CjwpiBo53v7DAPBgNVHRMBAf8EBTADAQH/MAoGCCqG\nSM49BAMCA0gAMEUCIQDsBq1C2vXy/4gc4LMGDwbbCvyRxLiNicEUKXSIf2V0dgIg\nDmv3Hw3oQty3TUBvkp+PNV3+CmkSjMo7N2/NtF+9u3A=\n-----END CERTIFICATE-----\n";
        let der = base64::engine::general_purpose::STANDARD
            .decode(
                PEM.lines()
                    .filter(|l| !l.starts_with("-----"))
                    .collect::<String>(),
            )
            .unwrap();

        *mode.lock().unwrap() = "hit";

        // Listar: las expectativas salen del catálogo mismo, no de que esté vacío.
        // Hay una ancla por cada entrada curada más la propia que devuelve el
        // almacén (que no es del catálogo).
        let catalogo = anclas::catalog();
        let vista = listar_anclas_smime("ana").await.unwrap();
        assert_eq!(vista.len(), catalogo.len() + 1);
        assert_eq!(
            vista.iter().filter(|a| a.from_catalog).count(),
            catalogo.len()
        );
        let propias: Vec<_> = vista.iter().filter(|a| !a.from_catalog).collect();
        assert_eq!(propias.len(), 1);
        assert_eq!(propias[0].fingerprint, HUELLA_PROPIA);
        assert!(propias[0].trusted);
        assert_eq!(propias[0].display_name, "CN=CA Interna");

        // Importar un PEM: el almacén recibe el DER, no el texto.
        importar_ancla_smime("ana", PEM.as_bytes()).await.unwrap();
        // Importar un DER crudo: viaja tal cual.
        importar_ancla_smime("ana", &der).await.unwrap();
        assert_eq!(
            *tienda.anclas_agregadas.lock().unwrap(),
            vec![der.clone(), der.clone()]
        );

        // Desconfiar manda la huella.
        desconfiar_ancla_smime("ana", "feedbeef").await.unwrap();
        assert_eq!(
            *tienda.anclas_quitadas.lock().unwrap(),
            vec!["feedbeef".to_string()]
        );

        // Confiar una huella que no está en la lista curada es error.
        assert!(!anclas::catalog()
            .iter()
            .any(|a| a.fingerprint == "feedbeef"));
        let error = confiar_ancla_smime("ana", "feedbeef").await.unwrap_err();
        assert!(error.contains("no está en la lista curada"), "{error}");
        assert_eq!(tienda.anclas_agregadas.lock().unwrap().len(), 2);

        // El comando de importar: lee el archivo y lo manda.
        let carpeta =
            std::env::temp_dir().join(format!("vasak-mail-anclas-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let archivo = carpeta.join("raiz.pem");
        std::fs::write(&archivo, PEM).unwrap();
        crate::comandos::importar_ancla_smime("ana".into(), archivo.to_string_lossy().into())
            .await
            .unwrap();
        assert_eq!(tienda.anclas_agregadas.lock().unwrap().len(), 3);
        assert_eq!(tienda.anclas_agregadas.lock().unwrap()[2], der);

        // Más de 1 MiB: demasiado grande, y no llega al almacén.
        let grande = carpeta.join("enorme.pem");
        std::fs::write(&grande, vec![b'a'; 1024 * 1024 + 1]).unwrap();
        assert_eq!(
            crate::comandos::importar_ancla_smime("ana".into(), grande.to_string_lossy().into())
                .await,
            Err("TooBig".to_string())
        );
        // Justo en el tope (1 MiB) no es demasiado grande: pasa la lectura acotada
        // y llega al almacén (que valida el contenido), nunca `TooBig`.
        let justo = carpeta.join("justo.der");
        std::fs::write(&justo, vec![b'a'; 1024 * 1024]).unwrap();
        crate::comandos::importar_ancla_smime("ana".into(), justo.to_string_lossy().into())
            .await
            .unwrap();
        assert_eq!(tienda.anclas_agregadas.lock().unwrap().len(), 4);
        // Un directorio no es un archivo.
        assert_eq!(
            crate::comandos::importar_ancla_smime("ana".into(), carpeta.to_string_lossy().into())
                .await,
            Err("Malformed".to_string())
        );
        // Una ruta que no existe.
        let inexistente = carpeta.join("no-existe.pem");
        let error = crate::comandos::importar_ancla_smime(
            "ana".into(),
            inexistente.to_string_lossy().into(),
        )
        .await
        .unwrap_err();
        assert!(error.contains("no se pudo leer el certificado"), "{error}");
        assert_eq!(tienda.anclas_agregadas.lock().unwrap().len(), 4);
        std::fs::remove_dir_all(&carpeta).unwrap();

        // El «no» recordado llega como la marca, no como el texto de D-Bus.
        *mode.lock().unwrap() = "denied";
        assert_eq!(
            importar_ancla_smime("ana", &der).await,
            Err(STORE_PERMISSION_DENIED.to_string())
        );
        assert_eq!(
            desconfiar_ancla_smime("ana", "feedbeef").await,
            Err(STORE_PERMISSION_DENIED.to_string())
        );
        assert_eq!(tienda.anclas_agregadas.lock().unwrap().len(), 4);
        assert_eq!(tienda.anclas_quitadas.lock().unwrap().len(), 1);
    }

    /// El JSON de una `Regla` usa los nombres del cable del servicio: acciones
    /// externally-tagged (`marcar_leido` suelto, `mover_a` como objeto) y los
    /// renames en español. Si alguno se desalinea, la lista aparecería vacía o
    /// una acción se perdería sin error.
    #[test]
    fn una_regla_va_y_vuelve_con_los_nombres_del_cable() {
        let regla = Regla {
            id: "r1".into(),
            name: "Banco".into(),
            active: true,
            matching: Coincidencia {
                operator: Operador::All,
                conditions: vec![Condicion {
                    field: Campo::Subject,
                    test: Prueba::StartsWith,
                    value: "Factura".into(),
                    negate: true,
                }],
            },
            actions: vec![Accion::MarkRead, Accion::MoveTo("Bancos".into())],
            stop: false,
        };
        let json = serde_json::to_string(&regla).unwrap();
        assert!(
            json.contains(r#""acciones":["marcar_leido",{"mover_a":"Bancos"}]"#),
            "{json}"
        );
        assert!(
            json.contains(r#""campo":"asunto","prueba":"empieza_con""#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Regla>(&json).unwrap(), regla);
    }

    // ── Identidad S/MIME: el memfd sellado y el código de error ──────────────

    /// Los sellos de un fd, como los ve quien lo recibe.
    fn seals_of(fd: &OwnedFd) -> rustix::fs::SealFlags {
        rustix::fs::fcntl_get_seals(fd).expect("el fd tiene que ser un memfd")
    }

    /// Lo que hay escrito en un memfd, leído desde el principio por un duplicado
    /// (comparte la posición con el original, así que se rebobina, como hace el
    /// servicio).
    fn contents_of(fd: &OwnedFd) -> Vec<u8> {
        use std::io::{Read, Seek, SeekFrom};

        let mut file = std::fs::File::from(fd.try_clone().unwrap());
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut out = Vec::new();
        file.read_to_end(&mut out).unwrap();
        out
    }

    /// **Lo que exige el servicio.** Sin `F_SEAL_WRITE` rechaza el fd como
    /// `Malformed`: quien recibe el secreto tiene que tener la garantía de que
    /// nadie lo cambia mientras lo lee.
    #[test]
    fn el_memfd_del_secreto_sale_sellado_contra_escritura_y_cambios_de_tamano() {
        use rustix::fs::SealFlags;

        let fd = sealed_memfd(b"secreto").unwrap();
        let seals = seals_of(&fd);

        assert!(seals.contains(SealFlags::WRITE), "{seals:?}");
        assert!(seals.contains(SealFlags::SHRINK), "{seals:?}");
        assert!(seals.contains(SealFlags::GROW), "{seals:?}");
        assert!(seals.contains(SealFlags::SEAL), "{seals:?}");
    }

    #[test]
    fn el_memfd_del_secreto_trae_exactamente_los_bytes_que_se_le_dieron() {
        // Con bytes que no son texto ni UTF-8 válido: un `.p12` es binario.
        let p12: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();

        assert_eq!(contents_of(&sealed_memfd(&p12).unwrap()), p12);
        assert_eq!(contents_of(&sealed_memfd(b"hunter2").unwrap()), b"hunter2");
        assert!(contents_of(&sealed_memfd(b"").unwrap()).is_empty());
    }

    /// El sello no es un adorno: una vez sellado, ni quien tiene el fd puede
    /// escribir, agrandar ni achicar el contenido.
    #[test]
    fn el_memfd_sellado_no_se_puede_modificar() {
        use std::io::Write;

        let fd = sealed_memfd(b"secreto").unwrap();
        let mut file = std::fs::File::from(fd.try_clone().unwrap());

        assert!(file.write_all(b"otro").is_err(), "se pudo escribir");
        assert!(file.set_len(1).is_err(), "se pudo achicar");
        assert!(file.set_len(1 << 20).is_err(), "se pudo agrandar");
        assert_eq!(contents_of(&fd), b"secreto");
    }

    /// Cada llamada da su propio memfd: el `.p12` y la contraseña no pueden
    /// compartir memoria.
    #[test]
    fn cada_secreto_va_en_su_propio_memfd() {
        let uno = sealed_memfd(b"uno").unwrap();
        let otro = sealed_memfd(b"otro").unwrap();

        assert_eq!(contents_of(&uno), b"uno");
        assert_eq!(contents_of(&otro), b"otro");
    }

    fn named(name: &str) -> StoreError {
        StoreError::Store {
            name: Some(name.into()),
            message: "x".into(),
        }
    }

    /// Cada error del servicio llega a la ventana como su código corto, que es
    /// por lo que ella elige el mensaje.
    #[test]
    fn cada_error_del_servicio_se_traduce_a_su_codigo() {
        for codigo in [
            "WrongPassword",
            "TooBig",
            "AddressMismatch",
            "UnsupportedLegacy",
            "Malformed",
            "KeyringLocked",
        ] {
            let nombre = format!("ar.net.vasak.os.AccountsSync.{codigo}");
            assert_eq!(smime_error_code(&named(&nombre)), codigo, "{nombre}");
        }
    }

    /// Lo que no es uno de los seis cae en `Failed`, que la ventana muestra
    /// como mensaje genérico: nombres desconocidos, errores sin nombre y los
    /// de «no hay servicio».
    #[test]
    fn lo_que_no_se_conoce_es_failed() {
        assert_eq!(
            smime_error_code(&named("ar.net.vasak.os.AccountsSync.Failed")),
            "Failed"
        );
        assert_eq!(
            smime_error_code(&named("org.freedesktop.DBus.Error.AccessDenied")),
            "Failed"
        );
        assert_eq!(
            smime_error_code(&StoreError::Store {
                name: None,
                message: "WrongPassword".into(),
            }),
            "Failed",
            "el texto no cuenta: sólo el nombre del error"
        );
        assert_eq!(smime_error_code(&StoreError::NotRunning), "Failed");
        assert_eq!(smime_error_code(&StoreError::Impostor), "Failed");
    }

    #[test]
    fn el_estado_smime_se_lee_con_y_sin_identidad() {
        let con: EstadoSmime = serde_json::from_str(
            r#"{"present":true,"email":"ana@ejemplo.org","not_after":"2027-01-31T00:00:00Z"}"#,
        )
        .unwrap();
        assert!(con.present);
        assert_eq!(con.email.as_deref(), Some("ana@ejemplo.org"));
        assert_eq!(con.not_after.as_deref(), Some("2027-01-31T00:00:00Z"));

        let sin: EstadoSmime = serde_json::from_str(r#"{"present":false}"#).unwrap();
        assert_eq!(sin, EstadoSmime::default());
    }

    /// Lo que recibió el servicio de mentira en una llamada a
    /// `ImportSmimeIdentity`: la cuenta y, por cada fd, sus sellos y su
    /// contenido leído desde el principio.
    #[derive(Debug, Clone, PartialEq)]
    struct SmimeCall {
        account_id: String,
        p12: (bool, Vec<u8>),
        password: (bool, Vec<u8>),
    }

    #[derive(zbus::DBusError, Debug)]
    #[zbus(prefix = "ar.net.vasak.os.AccountsSync")]
    enum FakeSmimeError {
        #[zbus(error)]
        ZBus(zbus::Error),
        WrongPassword(String),
    }

    /// **De punta a punta por el bus**: `importar_identidad_smime` arma la
    /// llamada `ImportSmimeIdentity(s, h, h)` y el servicio recibe los dos
    /// secretos, cada uno en un fd sellado contra escritura y con exactamente su
    /// contenido; y su error llega con el nombre de D-Bus y se traduce al código
    /// que entiende la ventana, por el cable de verdad y no armado a mano.
    ///
    /// No es una prueba aparte porque el cliente global es un `OnceLock` que
    /// guarda la conexión al **primer** bus: una segunda prueba con su propio bus
    /// hablaría con uno ya muerto. Cuelga de la que ya levanta el servicio.
    async fn importar_por_el_bus(sync: &FakeSync) {
        let p12_bytes = [0x30, 0x82, 0xff, 0x00, 0x01];
        let p12 = sealed_memfd(&p12_bytes).unwrap();
        let password = sealed_memfd("contraseña".as_bytes()).unwrap();

        importar_identidad_smime("ana", &p12, &password)
            .await
            .unwrap();

        assert_eq!(
            *sync.smime_calls.lock().unwrap(),
            vec![SmimeCall {
                account_id: "ana".into(),
                p12: (true, p12_bytes.to_vec()),
                password: (true, "contraseña".as_bytes().to_vec()),
            }]
        );

        sync.wrong_password
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let error = importar_identidad_smime("ana", &p12, &password)
            .await
            .unwrap_err();
        assert_eq!(smime_error_code(&error), "WrongPassword", "{error:?}");

        // Consultar y quitar, con la cuenta en el cable.
        assert_eq!(
            estado_identidad_smime("ana").await.unwrap(),
            EstadoSmime {
                present: true,
                email: Some("ana@ejemplo.org".into()),
                not_after: Some("2027-01-31T12:00:00Z".into()),
            }
        );
        assert_eq!(
            estado_identidad_smime("otra").await.unwrap(),
            EstadoSmime::default()
        );
        quitar_identidad_smime("ana").await.unwrap();
        assert_eq!(*sync.removed.lock().unwrap(), vec!["ana".to_string()]);
    }

    /// Lo que recibió el servicio de mentira en `ImportPgpIdentity`.
    #[derive(Debug, Clone, PartialEq)]
    struct PgpCall {
        account_id: String,
        key: (bool, Vec<u8>),
        passphrase: (bool, Vec<u8>),
    }

    /// Lo mismo que [`importar_por_el_bus`] para OpenPGP: `ImportPgpIdentity(s, h, h)`
    /// llega con la clave y la contraseña (vacía incluida) en fds sellados, el
    /// error se traduce al código de la ventana, y estado y quitar llevan la cuenta.
    async fn pgp_por_el_bus(sync: &FakeSync) {
        let key_bytes = b"-----BEGIN PGP PRIVATE KEY BLOCK-----";
        let key = sealed_memfd(key_bytes).unwrap();
        // Una clave sin proteger se importa con contraseña vacía.
        let vacia = sealed_memfd(b"").unwrap();

        importar_identidad_pgp("ana", &key, &vacia).await.unwrap();
        assert_eq!(
            *sync.pgp_calls.lock().unwrap(),
            vec![PgpCall {
                account_id: "ana".into(),
                key: (true, key_bytes.to_vec()),
                passphrase: (true, Vec::new()),
            }]
        );

        sync.pgp_wrong_password
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let error = importar_identidad_pgp("ana", &key, &vacia)
            .await
            .unwrap_err();
        assert_eq!(smime_error_code(&error), "WrongPassword", "{error:?}");

        assert_eq!(
            estado_identidad_pgp("ana").await.unwrap(),
            EstadoPgp {
                present: true,
                fingerprint: Some("AAAA BBBB".into()),
                uids: vec!["Ana <ana@ejemplo.org>".into()],
            }
        );
        assert_eq!(
            estado_identidad_pgp("otra").await.unwrap(),
            EstadoPgp::default()
        );
        // Los errores llegan como código pelado, no como texto descriptivo, y lo
        // que no se puede leer es «Failed»: la ventana sólo traduce códigos.
        assert_eq!(
            estado_identidad_pgp("mala").await.unwrap_err(),
            "WrongPassword"
        );
        assert_eq!(estado_identidad_pgp("rota").await.unwrap_err(), "Failed");
        assert_eq!(
            quitar_identidad_pgp("mala").await.unwrap_err(),
            "WrongPassword"
        );
        quitar_identidad_pgp("ana").await.unwrap();
        assert_eq!(*sync.pgp_removed.lock().unwrap(), vec!["ana".to_string()]);
    }

    /// `ResolveRecipientKey(s, s)` por el cable: el JSON del servicio llega
    /// entero, y los errores salen como código pelado o «Failed».
    async fn clave_de_destinatario_por_el_bus() {
        assert_eq!(
            resolver_clave_destinatario("ana", "lucia@ejemplo.org")
                .await
                .unwrap(),
            ClaveDestinatario {
                present: true,
                source: "wkd".into(),
                fingerprint: Some("CCCC DDDD".into()),
                expired: false,
                revoked: false,
            }
        );
        let vieja = resolver_clave_destinatario("ana", "vieja@ejemplo.org")
            .await
            .unwrap();
        assert!(vieja.expired && vieja.revoked, "{vieja:?}");
        assert_eq!(
            resolver_clave_destinatario("ana", "nadie@ejemplo.org")
                .await
                .unwrap(),
            ClaveDestinatario::default()
        );
        assert_eq!(
            resolver_clave_destinatario("ana", "mala@ejemplo.org")
                .await
                .unwrap_err(),
            "WrongPassword"
        );
        assert_eq!(
            resolver_clave_destinatario("ana", "rota@ejemplo.org")
                .await
                .unwrap_err(),
            "Failed"
        );
    }

    #[test]
    fn el_borrador_serializa_metodo_cifrado_solo_si_esta() {
        let sin = Borrador {
            para: vec!["juan@otro.com".into()],
            ..Default::default()
        };
        assert!(serde_json::to_value(&sin)
            .unwrap()
            .get("metodo_cifrado")
            .is_none());

        let con = Borrador {
            encrypt_method: Some(EncryptMethod::Pgp),
            ..sin
        };
        let json = serde_json::to_value(&con).unwrap();
        assert_eq!(json["metodo_cifrado"], serde_json::json!("pgp"), "{json}");
        assert!(json.get("encrypt_method").is_none(), "{json}");

        let reescrito = serde_json::to_string(&con).unwrap();
        assert_eq!(serde_json::from_str::<Borrador>(&reescrito).unwrap(), con);
    }

    #[test]
    fn un_borrador_viejo_sin_metodo_cifrado_se_lee_sin_cifrar() {
        let viejo: Borrador = serde_json::from_str(r#"{"para":["a@x.com"]}"#).unwrap();
        assert_eq!(viejo.encrypt_method, None);
    }

    #[test]
    fn la_clave_del_destinatario_se_lee_del_json_del_servicio() {
        let clave: ClaveDestinatario = serde_json::from_str(
            r#"{"present":true,"source":"wkd","fingerprint":"AAAA","expired":true,"revoked":false}"#,
        )
        .unwrap();
        assert!(clave.present && clave.expired && !clave.revoked);
        assert_eq!(clave.source, "wkd");
        assert_eq!(clave.fingerprint.as_deref(), Some("AAAA"));
        // Sin campos: no hay clave, y nada de lo demás se supone.
        let sin: ClaveDestinatario = serde_json::from_str(r#"{"present":false}"#).unwrap();
        assert_eq!(sin, ClaveDestinatario::default());
    }

    #[test]
    fn el_resultado_entero_se_lee_como_texto() {
        assert_eq!(outcome_of("\"entero\"").unwrap(), "entero");
        assert_eq!(
            outcome_of("\"sin_borrar_el_viejo\"").unwrap(),
            "sin_borrar_el_viejo"
        );
    }

    #[test]
    fn una_respuesta_que_no_es_json_se_rechaza() {
        assert!(outcome_of("entero").is_err());
        assert!(outcome_of("").is_err());
    }

    // ── Tope de tiempo del `authserv-id` de confianza (vasak-mail#101) ───────

    #[tokio::test]
    async fn la_lectura_que_llega_en_tiempo_se_devuelve_tal_cual() {
        let leido = leer_opcional_con_tope(std::time::Duration::from_secs(5), async {
            Ok::<String, String>("mx.google.com".into())
        })
        .await;
        assert_eq!(leido, "mx.google.com");
    }

    #[tokio::test]
    async fn la_lectura_con_error_queda_vacia() {
        let leido = leer_opcional_con_tope(std::time::Duration::from_secs(5), async {
            Err::<String, String>("el almacén no responde".into())
        })
        .await;
        assert_eq!(leido, "");
    }

    /// La que importa: un almacén colgado no cuelga la apertura del mensaje. Sin
    /// el tope, la lectura nunca vuelve; el `timeout` externo hace que en ese caso
    /// la prueba falle en vez de colgarse.
    #[tokio::test]
    async fn la_lectura_que_no_llega_nunca_vuelve_vacia_y_no_cuelga() {
        let leida = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            leer_opcional_con_tope(
                std::time::Duration::from_millis(20),
                std::future::pending::<Result<String, String>>(),
            ),
        )
        .await;
        assert_eq!(
            leida.expect("la lectura colgada tendría que haber vuelto por el tope"),
            ""
        );
    }
}
