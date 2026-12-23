/**
 * Qué decir de un mensaje firmado o cifrado, y qué adjuntos mostrar.
 *
 * Lo decide el servicio (`vasak-accounts-sync`): firma, verifica y descifra al
 * bajar el mensaje. Esta ventana sólo **traduce su estado a lo que se dibuja**,
 * y la regla que ordena todo es no decir más de lo que se sabe.
 *
 * - **El distintivo positivo se afirma sólo con la confianza cerrada.** La
 *   validación X.509 (cadena hasta una **ancla de confianza** de la cuenta,
 *   vigencia, Name Constraints) la hace el motor de `vasak-accounts` (#191), y
 *   su resultado llega en `valid`: `true` sólo cuando la firma cerró **y** su
 *   certificado ancla en una autoridad que la persona configuró. Acá se lee ese
 *   booleano —deliberadamente (vasak-mail#109), el cambio que el servicio dejó
 *   previsto— para distinguir «firmado y de confianza» de «firmado, no
 *   verificado». Se exige `valid === true` **y** firmante, nunca uno solo: un
 *   `valid` que no sea el booleano del servicio, o sin firma que ligue al
 *   remitente, no enciende nada. Un `valid` falso sobre un correo falsificado
 *   sería la mentira que la decisión #2 prohíbe, así que la llave es doble.
 * - **Sin firmante no hay distintivo.** Si la firma no se pudo comprobar el
 *   servicio manda `signer: null`: el mensaje se ve como sin firmar, que es lo
 *   honesto. Mostrar «firmado» algo cuya firma no cierra sería peor que callar.
 * - **Cifrado y firma son ortogonales**: un correo puede traer las dos cosas.
 */

import type { Adjunto } from '@/composables/use-correo';

/** El estado de cifrado tal como llega. `other` es un valor que no conocemos. */
export type EncryptionState = 'opened' | 'unavailable' | 'other';

/** `smime` de un mensaje abierto. `null` si no venía firmado ni cifrado. */
export interface SmimeStatus {
	/**
	 * `true` sólo cuando la firma cerró **y** su certificado ancla en una
	 * autoridad de confianza de la cuenta: lo decide el motor X.509 del servicio
	 * (vasak-accounts#191), no quien mandó el correo. Es lo único que habilita el
	 * distintivo positivo; se lee `=== true` (ver arriba).
	 */
	valid: boolean;
	signer: string | null;
	encryption: EncryptionState | null;
}

/**
 * Qué se ve del cifrado.
 *
 * - `opened`: el cuerpo que se muestra es el descifrado.
 * - `unavailable`: cifrado y no se pudo abrir (sin nuestra clave, ECC, un modo
 *   no soportado). **El cuerpo no se dibuja**, venga lo que venga.
 * - `pending`: no hay estado del servicio pero el mensaje trae un sobre S/MIME.
 *   Es la lectura en vivo, que no descifra: antes de que el sincronizador baje
 *   el cuerpo no se sabe si se podrá abrir, así que no es una alarma.
 */
export type EncryptionView = 'opened' | 'unavailable' | 'pending';

/**
 * El veredicto de confianza de una firma que cerró (vasak-mail#109).
 *
 * - `trusted`: el servicio mandó `valid === true` —la cadena X.509 cierra hasta
 *   una ancla de confianza de la cuenta—. Es el distintivo **positivo**: firmado
 *   y de confianza.
 * - `untrusted`: la firma es íntegra y liga al remitente, pero su certificado no
 *   ancla en ninguna autoridad de confianza. No es un error ni una garantía:
 *   firmado, no verificado. Es lo único que se mostraba antes de #109.
 *
 * `null` (en [`SmimeView`]) cuando no hay firma que mostrar: no se afirma nada.
 */
export type SignatureVerdict = 'trusted' | 'untrusted';

export interface SmimeView {
	/** El firmante, o `null` si no hay que mostrar ningún distintivo de firma. */
	signer: string | null;
	/**
	 * El veredicto de la firma, o `null` si no hay firma que mostrar. No es `null`
	 * exactamente cuando `signer` no lo es: los dos salen de la misma firma.
	 */
	signature: SignatureVerdict | null;
	encryption: EncryptionView | null;
	/** Si el cuerpo no se debe dibujar. */
	bodyHidden: boolean;
}

/** Los tipos de la parte que lleva la firma suelta de un `multipart/signed`. */
const SIGNATURE_TYPES = ['application/pkcs7-signature', 'application/x-pkcs7-signature'];
/** Los del sobre (`smime.p7m`): cifrado, o firma opaca. */
const ENVELOPE_TYPES = ['application/pkcs7-mime', 'application/x-pkcs7-mime'];

function typeOf(attachment: Adjunto): string {
	// Con parámetros o sin ellos, y sin importar las mayúsculas: lo escribió
	// quien mandó el mensaje.
	return attachment.tipo.split(';')[0].trim().toLowerCase();
}

/**
 * Los adjuntos que la persona tiene que ver.
 *
 * Saca la firma suelta (`smime.p7s`): aparece como un archivo más en todo correo
 * firmado y no es nada que alguien quiera abrir. Se descarta **por tipo y no por
 * nombre**: el nombre lo eligió el remitente, y un archivo cualquiera llamado
 * `smime.p7s` tiene que seguir apareciendo.
 *
 * El sobre (`smime.p7m`) **se queda**: en un cifrado que no se pudo abrir es la
 * única salida —se guarda y se abre con otro cliente—.
 */
export function visibleAttachments(attachments: Adjunto[]): Adjunto[] {
	return attachments.filter((a) => !SIGNATURE_TYPES.includes(typeOf(a)));
}

/** Lo que se dibuja de un mensaje, a partir de su estado y de sus adjuntos. */
export function describeSmime(
	smime: SmimeStatus | null | undefined,
	attachments: Adjunto[]
): SmimeView {
	if (!smime) {
		// Sin estado: la lectura en vivo no verifica ni descifra. Si hay un sobre,
		// hay algo que no se está viendo.
		const envelope = attachments.some((a) => ENVELOPE_TYPES.includes(typeOf(a)));
		return envelope
			? { signer: null, signature: null, encryption: 'pending', bodyHidden: true }
			: { signer: null, signature: null, encryption: null, bodyHidden: false };
	}

	const signer = smime.signer?.trim() ? smime.signer.trim() : null;
	// El veredicto de la firma. El positivo (`trusted`) se afirma SÓLO con
	// `valid === true` Y firmante: `=== true` para que nada que no sea el booleano
	// del servicio lo encienda, y firmante como segunda llave (el motor sólo da
	// `valid` sobre una firma que liga al remitente). Sin firma, `null`: callar.
	let signature: SignatureVerdict | null = null;
	if (signer != null) signature = smime.valid === true ? 'trusted' : 'untrusted';
	// Un valor que no conocemos cuenta como «no se pudo abrir»: afirmar que se
	// abrió algo de lo que no sabemos qué es sería lo contrario de lo conservador.
	const encryption: EncryptionView | null =
		smime.encryption == null ? null : smime.encryption === 'opened' ? 'opened' : 'unavailable';

	return { signer, signature, encryption, bodyHidden: encryption === 'unavailable' };
}
