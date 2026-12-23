//! Lo que la ventana le puede pedir al programa.
//!
//! Una capa fina sobre `correo.rs`: todo el trabajo lo hace el sincronizador.

use tauri::Manager;

use crate::anclas::AnchorView;
use crate::correo::{
    self, Abierto, AdjuntoParaMandar, Borrador, Casilla, ClaveDestinatario, Cuenta, EstadoPgp,
    EstadoSmime, Pospuesto, Regla, Resumen, Saliente, Seguimiento,
};
use crate::mailto::{MailtoDraft, PendingMailto};
use crate::store_access;

/// Las cuentas con correo, y cuánto tienen sin leer.
#[tauri::command]
pub async fn listar_cuentas() -> Result<Vec<Cuenta>, String> {
    correo::cuentas().await
}

/// Las carpetas de una cuenta.
#[tauri::command]
pub async fn listar_casillas(account_id: String) -> Result<Vec<Casilla>, String> {
    correo::casillas(&account_id).await
}

/// Los últimos mensajes de una carpeta.
#[tauri::command]
pub async fn listar_mensajes(account_id: String, casilla: String) -> Result<Vec<Resumen>, String> {
    correo::mensajes(&account_id, &casilla).await
}

/// Trae una imagen de un mensaje, cuando la persona la pidió.
///
/// No se llama solo nunca: existe porque alguien apretó un botón. Ver
/// `correo::imagen`.
#[tauri::command]
pub async fn traer_imagen(url: String) -> Result<correo::Imagen, String> {
    correo::imagen(&url).await
}

/// Busca en una casilla, preguntándole al servidor.
///
/// El filtro instantáneo sobre lo que ya está en la ventana no pasa por acá:
/// se hace en el frontend y no toca la red. Éste es el otro, el que llega más
/// allá de los últimos doscientos.
#[tauri::command]
pub async fn buscar_mensajes(
    account_id: String,
    casilla: String,
    terminos: String,
) -> Result<Vec<Resumen>, String> {
    correo::buscar(&account_id, &casilla, &terminos).await
}

/// El texto de un mensaje.
#[tauri::command]
pub async fn open_message(
    account_id: String,
    casilla: String,
    uid: u32,
    store_id: Option<i64>,
) -> Result<Abierto, String> {
    correo::open_message(&account_id, &casilla, uid, store_id).await
}

/// Marca un mensaje como leído en el servidor.
#[tauri::command]
pub async fn marcar_leido(account_id: String, casilla: String, uid: u32) -> Result<(), String> {
    correo::marcar_leido(&account_id, &casilla, uid).await
}

/// Mueve un mensaje a otra carpeta del servidor.
#[tauri::command]
pub async fn move_message(
    account_id: String,
    mailbox: String,
    uid: u32,
    destination: String,
) -> Result<String, String> {
    correo::move_message(&account_id, &mailbox, uid, &destination).await
}

/// Pospone un mensaje hasta una hora (epoch segundos).
#[tauri::command]
pub async fn snooze_message(
    account_id: String,
    mailbox: String,
    uid: u32,
    return_at: i64,
) -> Result<String, String> {
    correo::snooze_message(&account_id, &mailbox, uid, return_at).await
}

/// Los mensajes pospuestos de una cuenta.
#[tauri::command]
pub async fn list_snoozed(account_id: String) -> Result<Vec<Pospuesto>, String> {
    correo::list_snoozed(&account_id).await
}

/// Cancela el posponer de un mensaje.
#[tauri::command]
pub async fn cancel_snooze(account_id: String, message_id: String) -> Result<String, String> {
    correo::cancel_snooze(&account_id, &message_id).await
}

/// Los seguimientos pendientes de una cuenta.
#[tauri::command]
pub async fn list_followups(account_id: String) -> Result<Vec<Seguimiento>, String> {
    correo::list_followups(&account_id).await
}

/// Cancela el seguimiento de un mensaje enviado.
#[tauri::command]
pub async fn cancel_followup(account_id: String, message_id: String) -> Result<String, String> {
    correo::cancel_followup(&account_id, &message_id).await
}

/// Las reglas de correo de una cuenta, en orden de prioridad.
#[tauri::command]
pub async fn list_rules(account_id: String) -> Result<Vec<Regla>, String> {
    correo::list_rules(&account_id).await
}

/// Crea una regla y devuelve su id. `rule_json` es una `Regla` serializada.
#[tauri::command]
pub async fn create_rule(account_id: String, rule_json: String) -> Result<String, String> {
    correo::create_rule(&account_id, &rule_json).await
}

/// Reemplaza una regla existente.
#[tauri::command]
pub async fn update_rule(account_id: String, rule_json: String) -> Result<(), String> {
    correo::update_rule(&account_id, &rule_json).await
}

/// Borra una regla por su id.
#[tauri::command]
pub async fn delete_rule(account_id: String, rule_id: String) -> Result<(), String> {
    correo::delete_rule(&account_id, &rule_id).await
}

/// Reordena las reglas: `ids` en el nuevo orden de prioridad.
#[tauri::command]
pub async fn reorder_rules(account_id: String, ids: Vec<String>) -> Result<(), String> {
    correo::reorder_rules(&account_id, ids).await
}

/// Manda un mensaje a la papelera del servidor.
#[tauri::command]
pub async fn delete_message(
    account_id: String,
    mailbox: String,
    uid: u32,
) -> Result<String, String> {
    correo::delete_message(&account_id, &mailbox, uid).await
}

/// Pone un mensaje en la cola de salida.
#[tauri::command]
pub async fn enviar_mensaje(
    account_id: String,
    borrador: Borrador,
    no_antes_de: String,
) -> Result<String, String> {
    correo::enviar(&account_id, &borrador, &no_antes_de).await
}

/// Baja un adjunto y lo guarda donde la persona eligió.
///
/// Devuelve `true` si el archivo puede estar cortado.
#[tauri::command]
pub async fn guardar_adjunto(
    account_id: String,
    casilla: String,
    uid: u32,
    parte: String,
    destino: String,
) -> Result<bool, String> {
    correo::guardar_adjunto(&account_id, &casilla, uid, &parte, &destino).await
}

/// Lo que hay guardado, como JSON.
#[tauri::command]
pub fn leer_preferencias() -> String {
    crate::preferencias::leer()
}

/// Guarda una preferencia, conservando las demás.
#[tauri::command]
pub fn poner_preferencia(clave: String, valor: serde_json::Value) -> Result<(), String> {
    crate::preferencias::poner(&clave, valor)
}

/// Lee un archivo para adjuntarlo, desde una ruta que eligió la persona.
#[tauri::command]
pub async fn leer_adjunto(ruta: String) -> Result<AdjuntoParaMandar, String> {
    correo::leer_adjunto(&ruta)
}

/// Lo que está esperando salir.
#[tauri::command]
pub async fn listar_salientes() -> Result<Vec<Saliente>, String> {
    correo::salientes().await
}

/// Saca un mensaje de la cola sin mandarlo. **Se pierde lo escrito**, así que la
/// ventana tiene que preguntar antes.
#[tauri::command]
pub async fn descartar_saliente(id: String) -> Result<(), String> {
    correo::descartar(&id).await
}

/// El `mailto:` con el que se abrió la aplicación, una sola vez.
///
/// Lo pide la ventana cuando terminó de cargar. **Se lo lleva**: una recarga del
/// WebView —que en desarrollo pasa a cada rato, y en producción puede pasar
/// después de un error— volvería a abrir el mismo mensaje encima de lo que se
/// estuviera escribiendo.
///
/// Devuelve `None` cuando la aplicación se abrió normalmente, que es casi
/// siempre.
#[tauri::command]
pub fn take_pending_mailto(app: tauri::AppHandle) -> Option<MailtoDraft> {
    let estado = app.state::<PendingMailto>();
    let mut guardado = estado.0.lock().ok()?;

    guardado.take()
}

/// Lee el archivo que eligió la persona y lo sella, junto con la contraseña, en
/// dos memfd. Es I/O bloqueante: va fuera del hilo async. Antes de leerlo entero
/// se comprueba que sea un archivo y que no pese de más —si no, un fifo o un
/// archivo enorme mal elegido trabaría la ventana antes de que el servicio
/// aplique su tope—.
async fn sellar_archivo_y_contrasena(
    ruta: String,
    contrasena: String,
    maximo: u64,
) -> Result<(std::os::fd::OwnedFd, std::os::fd::OwnedFd), String> {
    tokio::task::spawn_blocking(move || {
        let datos =
            std::fs::metadata(&ruta).map_err(|e| format!("no se pudo leer el certificado: {e}"))?;
        if !datos.is_file() {
            return Err("Malformed".to_string());
        }
        if datos.len() > maximo {
            return Err("TooBig".to_string());
        }
        let archivo =
            std::fs::read(&ruta).map_err(|e| format!("no se pudo leer el certificado: {e}"))?;
        Ok((
            correo::sealed_memfd(&archivo)?,
            correo::sealed_memfd(contrasena.as_bytes())?,
        ))
    })
    .await
    .map_err(|_| "Failed".to_string())?
}

/// Importa una identidad S/MIME en una cuenta, desde un `.p12` que eligió la
/// persona y la contraseña que lo abre.
///
/// El `.p12` lo lee **esta aplicación** —no el servicio, que correría como la
/// persona y podría leer cualquier archivo suyo: la ruta la eligió ella en el
/// diálogo del sistema—. Nunca se copia a un temporal: va del disco al memfd
/// sellado y de ahí al bus. Los dos [`std::os::fd::OwnedFd`] viven hasta después
/// del `await` y se cierran por `drop` al salir, también en el camino de error.
///
/// **La contraseña no se registra en ningún lado.** Se sella en un memfd y se
/// deja caer de alcance.
#[tauri::command]
pub async fn importar_identidad_smime(
    account_id: String,
    ruta: String,
    contrasena: String,
) -> Result<(), String> {
    // Mismo máximo que el servidor (`MAX_SMIME_PKCS12_BYTES`): un `.p12` son KB.
    let (p12_fd, password_fd) =
        sellar_archivo_y_contrasena(ruta, contrasena, 8 * 1024 * 1024).await?;
    correo::importar_identidad_smime(&account_id, &p12_fd, &password_fd)
        .await
        .map_err(|e| correo::smime_error_code(&e).into())
}

/// El estado de la identidad S/MIME de una cuenta: si hay una, de qué dirección
/// es y cuándo vence.
#[tauri::command]
pub async fn estado_identidad_smime(account_id: String) -> Result<EstadoSmime, String> {
    correo::estado_identidad_smime(&account_id).await
}

/// Quita la identidad S/MIME de una cuenta.
#[tauri::command]
pub async fn quitar_identidad_smime(account_id: String) -> Result<(), String> {
    correo::quitar_identidad_smime(&account_id).await
}

/// Importa una identidad OpenPGP en una cuenta, desde el archivo de clave
/// secreta que eligió la persona y su contraseña (puede ser vacía si la clave
/// no está protegida). Mismo camino que S/MIME: archivo y contraseña van del
/// disco a memfd sellados, sin pasar por la ventana ni registrarse.
#[tauri::command]
pub async fn importar_identidad_pgp(
    account_id: String,
    ruta: String,
    contrasena: String,
) -> Result<(), String> {
    // Mismo máximo que el servidor (`MAX_PGP_KEY_BYTES`).
    let (key_fd, passphrase_fd) =
        sellar_archivo_y_contrasena(ruta, contrasena, 1024 * 1024).await?;
    correo::importar_identidad_pgp(&account_id, &key_fd, &passphrase_fd)
        .await
        .map_err(|e| correo::smime_error_code(&e).into())
}

/// El estado de la identidad OpenPGP de una cuenta.
#[tauri::command]
pub async fn estado_identidad_pgp(account_id: String) -> Result<EstadoPgp, String> {
    correo::estado_identidad_pgp(&account_id).await
}

/// La clave de cifrado de un destinatario. No muta nada; el servicio decide si
/// sale a la red (WKD).
#[tauri::command]
pub async fn resolver_clave_destinatario(
    account_id: String,
    address: String,
) -> Result<ClaveDestinatario, String> {
    correo::resolver_clave_destinatario(&account_id, &address).await
}

/// Quita la identidad OpenPGP de una cuenta.
#[tauri::command]
pub async fn quitar_identidad_pgp(account_id: String) -> Result<(), String> {
    correo::quitar_identidad_pgp(&account_id).await
}

/// Las anclas de confianza S/MIME de una cuenta: la lista curada con el estado de
/// confianza de cada una, y después las que importó la persona. Sólo lectura.
#[tauri::command]
pub async fn listar_anclas_smime(account_id: String) -> Result<Vec<AnchorView>, String> {
    correo::listar_anclas_smime(&account_id).await
}

/// Confía una ancla de la lista curada en una cuenta, por su huella. Cambia qué
/// firmas se creen válidas, así que el almacén pide el permiso del correo.
#[tauri::command]
pub async fn confiar_ancla_smime(account_id: String, fingerprint: String) -> Result<(), String> {
    correo::confiar_ancla_smime(&account_id, &fingerprint).await
}

/// Desconfía una ancla de una cuenta por su huella (sea del catálogo o propia).
/// Mismo permiso que confiar.
#[tauri::command]
pub async fn desconfiar_ancla_smime(account_id: String, fingerprint: String) -> Result<(), String> {
    correo::desconfiar_ancla_smime(&account_id, &fingerprint).await
}

/// Importa una ancla de confianza S/MIME propia (la CA de una organización) desde
/// un archivo que eligió la persona. El certificado es público: se lee acá y
/// viaja como bytes; lo valida el almacén. Se comprueba que sea un archivo y la
/// lectura va acotada al tope, para que un fifo o un archivo enorme mal elegido
/// no trabe la ventana.
#[tauri::command]
pub async fn importar_ancla_smime(account_id: String, ruta: String) -> Result<(), String> {
    // Un certificado son KB; una cadena PEM holgada, a lo sumo decenas. 1 MiB
    // sobra y corta un archivo mal elegido antes de leerlo.
    const MAXIMO: u64 = 1024 * 1024;
    let contenido = tokio::task::spawn_blocking(move || {
        use std::io::Read as _;
        let datos =
            std::fs::metadata(&ruta).map_err(|e| format!("no se pudo leer el certificado: {e}"))?;
        if !datos.is_file() {
            return Err("Malformed".to_string());
        }
        // La lectura va acotada a `MAXIMO + 1`, no a `datos.len()`: si el archivo
        // crece entre el `metadata` y la lectura (TOCTOU), igual no se carga más
        // de un byte por encima del tope y se corta con `TooBig`.
        let archivo = std::fs::File::open(&ruta)
            .map_err(|e| format!("no se pudo leer el certificado: {e}"))?;
        let mut buffer = Vec::new();
        archivo
            .take(MAXIMO + 1)
            .read_to_end(&mut buffer)
            .map_err(|e| format!("no se pudo leer el certificado: {e}"))?;
        if buffer.len() as u64 > MAXIMO {
            return Err("TooBig".to_string());
        }
        Ok(buffer)
    })
    .await
    .map_err(|_| "Failed".to_string())??;
    correo::importar_ancla_smime(&account_id, &contenido).await
}

/// Vuelve a pedir el permiso para leer el correo del almacén.
///
/// Llama a `RequestAgain` de `vasak-permissions` en el **bus de sistema**: ese
/// método olvida **sólo** la decisión de esta ventana sobre `store.email` —nunca
/// concede—, así que el próximo intento de leer vuelve a abrir el diálogo. Quién
/// llama lo decide el servicio por la conexión, no un parámetro: esta ventana
/// sólo puede re-pedirse el permiso **a sí misma**, y hay un techo contra la
/// fatiga de permisos. Capa fina sobre `store_access`, donde vive —y se prueba—
/// la lógica de cada desenlace.
#[tauri::command]
pub async fn request_mail_access_again() -> store_access::ReaskOutcome {
    use store_access::{ReaskOutcome, EMAIL_RESOURCE, SERVICE_NAME};

    let connection = match zbus::Connection::system().await {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!(
                "[correo] no se pudo abrir el bus de sistema para re-pedir el permiso: {error}"
            );
            return ReaskOutcome::Failed {
                detail: error.to_string(),
            };
        }
    };
    let outcome = store_access::request_again(&connection, SERVICE_NAME, EMAIL_RESOURCE).await;
    if let ReaskOutcome::Failed { detail } = &outcome {
        eprintln!("[correo] no se pudo volver a pedir el permiso: {detail}");
    }
    outcome
}
