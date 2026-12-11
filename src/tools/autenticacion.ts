/**
 * Qué decir de la autenticación del remitente (SPF/DKIM/DMARC) que **el servidor
 * de la persona** informó en `Authentication-Results`. vasak-mail#96.
 *
 * El dato no lo pone quien manda el correo: lo estampa el servidor de entrada al
 * recibirlo, y el servicio se queda sólo con la cabecera de arriba de todo (ver
 * `auth_results.rs` del sincronizador). Acá se **traduce ese estado a lo que se
 * dibuja**, con la misma honestidad que `tools/pgp.ts`:
 *
 * - Un `pass` **no** sube la confianza por nuestra cuenta ni pone tilde verde:
 *   lo más que se dice es «autenticado», un distintivo informativo.
 * - Lo que aporta valor es el **aviso** cuando la autenticación falla: DMARC
 *   comprueba que el dominio del `From` esté alineado, así que un `dmarc=fail` es
 *   la señal más clara de un remitente falsificado.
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
	spf?: AuthResult | null;
	dkim?: AuthResult | null;
	dmarc?: AuthResult | null;
}

/** El veredicto que se dibuja. */
export type AuthVerdict =
	/** DMARC pasó, o SPF y DKIM pasaron: distintivo «autenticado», informativo. */
	| 'authenticated'
	/** DMARC falló (o SPF falló sin DKIM que lo salve): aviso de remitente falsificado. */
	| 'suspicious'
	/** Ni una cosa ni la otra: no se muestra nada. */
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

	let verdict: AuthVerdict = 'unknown';

	// Sospechoso: DMARC falló —comprueba la alineación del dominio del `From`, así
	// que su falla es la señal de falsificación— o, sin DMARC, SPF falló y DKIM no
	// lo salvó. Se pide que DKIM **no** haya pasado para no alarmar con un reenvío,
	// que rompe SPF pero suele conservar la firma DKIM.
	if (dmarc === 'fail' || (dmarc == null && spf === 'fail' && dkim !== 'pass')) {
		verdict = 'suspicious';
	} else if (dmarc === 'pass' || (spf === 'pass' && dkim === 'pass')) {
		verdict = 'authenticated';
	}

	return { verdict, spf, dkim, dmarc };
}
