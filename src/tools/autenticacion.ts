/**
 * Qué decir de la autenticación del remitente (SPF/DKIM/DMARC) que **el servidor
 * de la persona** informó en `Authentication-Results`. vasak-mail#96.
 *
 * El dato no lo pone quien manda el correo: lo estampa el servidor de entrada al
 * recibirlo, y el servicio se queda sólo con la cabecera de arriba de todo (ver
 * `auth_results.rs` del sincronizador). Acá se **traduce ese estado a lo que se
 * dibuja**, con la misma honestidad que `tools/pgp.ts`:
 *
 * - **Sólo se avisa, no se tranquiliza.** Un `pass` no se afirma como
 *   «autenticado»: sería de fiar únicamente si supiéramos que la cabecera la puso
 *   el servidor de la cuenta, y eso todavía no se valida (el `authserv-id` contra
 *   la cuenta es un seguimiento). Afirmar «autenticado» sobre una cabecera que el
 *   remitente pudo falsificar es la mentira que la decisión #2 prohíbe.
 * - Lo que aporta valor es el **aviso** cuando la autenticación falla: DMARC
 *   comprueba que el dominio del `From` esté alineado, así que un `dmarc=fail` es
 *   la señal más clara de un remitente falsificado. Y un `fail` no es
 *   falsificable: nadie forja un `fail` en contra de la persona.
 * - Lo que no alcanza para avisar queda en «no concluyente» y no se muestra: ni
 *   se tranquiliza ni se alarma sin motivo (decisión #2).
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
	spf?: AuthResult | null;
	dkim?: AuthResult | null;
	dmarc?: AuthResult | null;
}

/**
 * El veredicto que se dibuja.
 *
 * **No hay un veredicto «autenticado».** Un `pass` sólo es de fiar si la cabecera
 * `Authentication-Results` la puso el servidor de la persona, y hoy no se valida
 * el `authserv-id` contra la cuenta: si el servidor no la estampa, la cabecera la
 * pudo poner quien mandó el correo y un `dmarc=pass` falso daría «autenticado»
 * sobre un correo falsificado. Decir «autenticado» ahí sería la mentira que la
 * decisión #2 prohíbe. Así que sólo se **avisa** (el `fail` no es falsificable:
 * nadie forja un `fail` en contra de uno); el distintivo positivo vuelve cuando
 * se valide el `authserv-id` (seguimiento).
 */
export type AuthVerdict =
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

const SIN_AUTENTICACION: AuthView = {
	verdict: 'unknown',
	spf: null,
	dkim: null,
	dmarc: null,
};

export function describeAutenticacion(auth: AuthResults | null | undefined): AuthView {
	if (!auth) return SIN_AUTENTICACION;

	const spf = normalizar(auth.spf);
	const dkim = normalizar(auth.dkim);
	const dmarc = normalizar(auth.dmarc);

	// Sospechoso: DMARC falló —comprueba la alineación del dominio del `From`, así
	// que su falla es la señal de falsificación— o, sin DMARC, SPF falló y DKIM no
	// lo salvó. Se pide que DKIM **no** haya pasado para no alarmar con un reenvío,
	// que rompe SPF pero suele conservar la firma DKIM. No hay rama «autenticado»:
	// un `pass` no se afirma sin validar el `authserv-id` (ver `AuthVerdict`).
	const verdict: AuthVerdict =
		dmarc === 'fail' || (dmarc == null && spf === 'fail' && dkim !== 'pass')
			? 'suspicious'
			: 'unknown';

	return { verdict, spf, dkim, dmarc };
}
