/**
 * Qué decir de la autenticación del remitente (SPF/DKIM/DMARC) que **el servidor
 * de la persona** informó en `Authentication-Results`. vasak-mail#96.
 *
 * El dato no lo pone quien manda el correo: lo estampa el servidor de entrada al
 * recibirlo, y el servicio se queda sólo con la cabecera de arriba de todo (ver
 * `auth_results.rs` del sincronizador). Acá se **traduce ese estado a lo que se
 * dibuja**, con la misma honestidad que `tools/pgp.ts`:
 *
 * - **El distintivo positivo se afirma sólo si la cabecera es del servidor de la
 *   persona.** Un `pass` es de fiar únicamente si sabemos que la cabecera la puso
 *   ese servidor y no quien mandó el correo. Eso se decide comparando el
 *   `authserv-id` observado con el `authserv-id` de **confianza** de la cuenta
 *   (vasak-mail#101): sólo si coinciden —y DMARC pasó— se dice «autenticado». Sin
 *   un `authserv-id` de confianza configurado, o sin coincidencia, no se afirma
 *   nada: hacerlo sobre una cabecera que el remitente pudo falsificar es la
 *   mentira que la decisión #2 prohíbe.
 * - Lo que aporta valor incluso sin esa validación es el **aviso** cuando la
 *   autenticación falla: DMARC comprueba que el dominio del `From` esté alineado,
 *   así que un `dmarc=fail` es la señal más clara de un remitente falsificado. Y
 *   un `fail` no es falsificable: nadie forja un `fail` en contra de la persona.
 * - Lo que no alcanza para afirmar ni para avisar queda en «no concluyente» y no
 *   se muestra: ni se tranquiliza ni se alarma sin motivo (decisión #2).
 */

/** El resultado de un método, como lo manda el servicio (RFC 8601). */
export type AuthResult =
	| 'pass'
	| 'fail'
	| 'softfail'
	| 'neutral'
	| 'none'
	| 'temperror'
	| 'permerror'
	| 'other';

/** `authentication` de un mensaje abierto. `null` si no había cabecera de confianza. */
export interface AuthResults {
	/**
	 * El `authserv-id` de la cabecera de confianza: con qué nombre se identificó
	 * el servidor que la estampó (p. ej. `mx.google.com`), tal como vino —sin
	 * pasar a minúsculas—. Ausente si no había uno legible. Se coteja contra el
	 * `authserv-id` de confianza de la cuenta para saber si la cabecera es de
	 * veras del servidor de la persona; sin esa coincidencia un `pass` no se
	 * afirma. vasak-mail#101.
	 */
	authserv_id?: string | null;
	spf?: AuthResult | null;
	dkim?: AuthResult | null;
	dmarc?: AuthResult | null;
}

/**
 * El veredicto que se dibuja.
 *
 * El distintivo positivo **vuelve** (vasak-mail#101), pero gateado: sólo se
 * afirma «autenticado» cuando se pudo **atar la cabecera al servidor de la
 * persona**. Un `pass` es de fiar únicamente si la cabecera `Authentication-
 * Results` la puso ese servidor y no quien mandó el correo; eso se decide
 * comparando el `authserv-id` observado con el `authserv-id` de **confianza** de
 * la cuenta. Sin esa coincidencia —o sin un `authserv-id` de confianza
 * configurado— no se afirma nada: un `dmarc=pass` sobre una cabecera que el
 * remitente pudo poner sería la mentira que la decisión #2 prohíbe. El `fail`
 * sigue sin necesitar esa validación: nadie forja un `fail` en contra de uno.
 */
export type AuthVerdict =
	/**
	 * La cabecera es del servidor de la cuenta (su `authserv-id` coincide) y DMARC
	 * pasó: remitente autenticado, se muestra el distintivo positivo.
	 */
	| 'authenticated'
	/** DMARC falló (o SPF falló sin DKIM que lo salve): aviso de remitente falsificado. */
	| 'suspicious'
	/** Ni sospechoso ni algo que se pueda afirmar: no se muestra nada. */
	| 'unknown';

export interface AuthView {
	verdict: AuthVerdict;
	spf: AuthResult | null;
	dkim: AuthResult | null;
	dmarc: AuthResult | null;
}

const RESULTS: ReadonlySet<AuthResult> = new Set([
	'pass',
	'fail',
	'softfail',
	'neutral',
	'none',
	'temperror',
	'permerror',
	'other',
]);

/** Un valor que no conocemos cuenta como «other» (no concluyente): lo conservador. */
function normalizar(valor: AuthResult | null | undefined): AuthResult | null {
	if (valor == null) return null;
	return RESULTS.has(valor) ? valor : 'other';
}

/**
 * Pasa a minúsculas **sólo** `A`–`Z`. Los `authserv-id` son ASCII (RFC 8601), y
 * `String.prototype.toLowerCase` haría pliegues Unicode —`İ` → `i̇`, `K` (Kelvin)
 * → `k`— que podrían **fabricar** una coincidencia entre un id observado y el de
 * confianza. Acá la seguridad del distintivo vive en la comparación: se baja de
 * caja carácter ASCII por carácter ASCII y nada más.
 */
function bajarAscii(texto: string): string {
	let salida = '';
	for (let i = 0; i < texto.length; i++) {
		const codigo = texto.charCodeAt(i);
		salida += codigo >= 0x41 && codigo <= 0x5a ? String.fromCharCode(codigo + 0x20) : texto[i];
	}
	return salida;
}

/**
 * Si dos `authserv-id` son el mismo: **ASCII sin distinguir mayúsculas**, y nada
 * más. No se normaliza Unicode ni IDN ni se sacan puntos ni se parte por `.`:
 * cualquier normalización de más abriría un hueco (`mx.google.com` no es
 * `mx.google.com.evil.test`, ni `mx.gοogle.com` con una `o` griega). Se recortan
 * los extremos; el resto se compara literal. Dos cadenas vacías **no** coinciden:
 * sin valor no hay con qué atar la cabecera a nada.
 */
function mismoAuthservId(observado: string, confianza: string): boolean {
	const a = observado.trim();
	const b = confianza.trim();
	if (a === '' || b === '') return false;
	return bajarAscii(a) === bajarAscii(b);
}

const SIN_AUTENTICACION: AuthView = {
	verdict: 'unknown',
	spf: null,
	dkim: null,
	dmarc: null,
};

/**
 * Traduce la autenticación informada a lo que se dibuja.
 *
 * `trustedAuthservId` es el `authserv-id` de **confianza** de la cuenta (con qué
 * nombre se identifica su servidor de entrada): lo trae `Abierto` desde el
 * almacén (`GetTrustedAuthservId`). Vacío o ausente quiere decir **no
 * configurado**, y entonces el distintivo positivo nunca se muestra (fail-safe):
 * sin con qué cotejar, no hay forma de saber si la cabecera la puso ese servidor.
 * Es opcional justamente para que esa ausencia caiga, sola, en el lado seguro.
 */
export function describeAutenticacion(
	auth: AuthResults | null | undefined,
	trustedAuthservId?: string | null
): AuthView {
	if (!auth) return SIN_AUTENTICACION;

	const spf = normalizar(auth.spf);
	const dkim = normalizar(auth.dkim);
	const dmarc = normalizar(auth.dmarc);

	// Sospechoso: DMARC falló —comprueba la alineación del dominio del `From`, así
	// que su falla es la señal de falsificación— o, sin DMARC, SPF falló y DKIM no
	// lo salvó. Se pide que DKIM **no** haya pasado para no alarmar con un reenvío,
	// que rompe SPF pero suele conservar la firma DKIM. El `fail` no necesita
	// validar el `authserv-id`: nadie forja un `fail` en contra de uno.
	const suspicious = dmarc === 'fail' || (dmarc == null && spf === 'fail' && dkim !== 'pass');

	// Autenticado: el único veredicto que **afirma** algo, y por eso el más
	// exigente. Hacen falta las tres, juntas:
	//
	//  1. La cuenta tiene un `authserv-id` de confianza configurado (si no, no hay
	//     con qué atar la cabecera a su servidor → no se afirma nada). Lo asegura
	//     `mismoAuthservId`, que trata el vacío como «no coincide».
	//  2. El `authserv-id` observado en la cabecera coincide con ése (ASCII sin
	//     mayúsculas). Esto es lo que cierra el hueco de #96: prueba que la cabecera
	//     la puso el servidor de la persona y no quien mandó el correo. Una cabecera
	//     `Authentication-Results` falsificada trae otro `authserv-id` (o ninguno),
	//     así que no coincide y no gana.
	//  3. DMARC pasó. De los tres métodos, DMARC es el único que comprueba que el
	//     dominio del `From` **que se ve** esté alineado; SPF y DKIM pueden pasar
	//     para un dominio distinto del que figura como remitente. Afirmar «remitente
	//     autenticado» con sólo SPF o DKIM dejaría pasar un `From` falsificado, que
	//     es justo lo que el distintivo promete descartar.
	//
	// Falta cualquiera: no se afirma nada (a lo sumo, el aviso de arriba).
	const authenticated =
		!suspicious &&
		dmarc === 'pass' &&
		mismoAuthservId(auth.authserv_id ?? '', trustedAuthservId ?? '');

	const verdict: AuthVerdict = suspicious
		? 'suspicious'
		: authenticated
			? 'authenticated'
			: 'unknown';

	return { verdict, spf, dkim, dmarc };
}
