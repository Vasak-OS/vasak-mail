/**
 * Enlaces engañosos en un correo con formato. vasak-mail#96.
 *
 * Un correo HTML puede mostrar un texto —«www.tu-banco.com»— y mandar a otro
 * lado. Es el fraude más común que hay, y el visor no lo nota porque el cuerpo se
 * dibuja aislado. Acá se mira el HTML **ya saneado** (sin `<script>`, sin `on*`)
 * y se marcan dos cosas:
 *
 * - **Dominio que no coincide**: el texto visible nombra un sitio distinto del
 *   que apunta el `href`. Sólo cuando el texto **nombra un dominio** —no un
 *   «hacé clic acá»—, comparando el dominio registrable de los dos.
 * - **Punycode / homográfico**: el `href` va a un host con una etiqueta `xn--`,
 *   que puede imitar letras de otro alfabeto para parecerse a un sitio conocido.
 *
 * Como `conLasImagenes`, trabaja **sobre el texto y con expresiones regulares** y
 * no sobre un árbol DOM: lo que mira ya viene saneado, no se inserta en ningún
 * lado, y así se puede probar sin un navegador. Lo peor que produce un error acá
 * es un aviso de más o de menos; nunca ejecuta nada.
 *
 * Es informativo: en el visor los enlaces no navegan igual (el contenedor está
 * sellado). El aviso existe para la persona que podría copiar el enlace o
 * confiar en lo que el texto dice.
 */

/** Un enlace cuyo destino no es el que aparenta. */
export interface EnlaceSospechoso {
	/** El texto visible del enlace, recortado. */
	texto: string;
	/** El host real al que apunta el `href`. */
	host: string;
	/** Por qué se marcó. */
	motivo: 'mismatch' | 'punycode';
}

/** Cuántos enlaces sospechosos se listan como mucho: un aviso, no una tabla. */
const TOPE = 10;

/**
 * Sufijos públicos de dos niveles que hay que mirar como uno solo. No es la lista
 * completa (son miles): es una aproximación con los más comunes, para que
 * `banco.com.ar` ↔ `banco.com.ar` no se marque por mirar sólo `com.ar`. Un sufijo
 * que falte sólo puede causar un aviso de más entre dos subdominios del mismo
 * sitio, nunca uno de menos en un fraude.
 */
const SUFIJOS_DOBLES: ReadonlySet<string> = new Set([
	'com.ar',
	'com.br',
	'com.mx',
	'com.uy',
	'com.co',
	'com.pe',
	'com.au',
	'co.uk',
	'org.uk',
	'co.jp',
	'co.nz',
	'co.za',
	'com.tr',
	'com.cn',
]);

/** Deshace las entidades que el saneador dejó en un atributo. */
function desescapar(valor: string): string {
	return valor
		.replace(/&quot;/g, '"')
		.replace(/&#39;/g, "'")
		.replace(/&lt;/g, '<')
		.replace(/&gt;/g, '>')
		.replace(/&amp;/g, '&');
}

/** El dominio registrable de un host: las últimas dos etiquetas, o tres si el
 * sufijo es de dos niveles. Vacío si el host no parece un dominio. */
function dominioRegistrable(host: string): string {
	const limpio = host
		.toLowerCase()
		.replace(/\.$/, '')
		.replace(/^www\./, '');
	const partes = limpio.split('.').filter(Boolean);
	if (partes.length < 2) return '';
	const dosUltimas = partes.slice(-2).join('.');
	if (partes.length >= 3 && SUFIJOS_DOBLES.has(dosUltimas)) {
		return partes.slice(-3).join('.');
	}
	return dosUltimas;
}

/** El host de un `href`, sólo para http/https. `null` para mailto, anclas,
 * relativos y lo que no se pueda parsear. */
function hostDeHref(href: string): string | null {
	try {
		const url = new URL(href);
		if (url.protocol !== 'http:' && url.protocol !== 'https:') return null;
		return url.hostname || null;
	} catch {
		return null;
	}
}

/**
 * El host que **nombra** un texto visible, si es que nombra uno. `null` cuando el
 * texto no parece una dirección («hacé clic acá», «ver factura»): así no se marca
 * un enlace cuyo texto no promete ningún destino.
 */
function hostDelTexto(texto: string): string | null {
	const limpio = texto.trim();
	if (!limpio || /\s/.test(limpio)) {
		// Con espacios no es una dirección; y si trae una URL embebida en una
		// frase, no se puede saber que el texto «promete» ese sitio.
		if (/^https?:\/\/\S+$/i.test(limpio)) {
			return hostDeHref(limpio);
		}
		return null;
	}
	if (/^https?:\/\//i.test(limpio)) {
		return hostDeHref(limpio);
	}
	// Un host pelado, con o sin ruta: `tu-banco.com`, `tu-banco.com/login`.
	const m = limpio.match(/^([a-z0-9-]+(?:\.[a-z0-9-]+)+)(?:[/?#].*)?$/i);
	if (!m) return null;
	const host = m[1];
	// Tiene que terminar en un TLD de letras: descarta `v1.2`, `archivo.zip`… no,
	// `.zip` es un TLD real; se exige al menos un punto y un TLD de 2+ letras.
	if (!/\.[a-z]{2,}$/i.test(host)) return null;
	return host;
}

/** Si alguna etiqueta del host es punycode (`xn--`). */
function esPunycode(host: string): boolean {
	return host
		.toLowerCase()
		.split('.')
		.some((etiqueta) => etiqueta.startsWith('xn--'));
}

const ANCLA = /<a\b([^>]*?)>([\s\S]*?)<\/a>/gi;
const HREF = /\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/i;

/**
 * Los enlaces engañosos del HTML saneado de un mensaje. Vacío si no hay ninguno.
 */
export function enlacesEngañosos(html: string): EnlaceSospechoso[] {
	const vistos = new Set<string>();
	const sospechosos: EnlaceSospechoso[] = [];

	for (const coincidencia of html.matchAll(ANCLA)) {
		if (sospechosos.length >= TOPE) break;

		const atributos = coincidencia[1];
		const interior = coincidencia[2];

		const hrefCrudo = atributos.match(HREF);
		if (!hrefCrudo) continue;
		const href = desescapar(hrefCrudo[1] ?? hrefCrudo[2] ?? hrefCrudo[3] ?? '');
		const host = hostDeHref(href);
		if (!host) continue;

		const texto = desescapar(interior.replace(/<[^>]*>/g, ''))
			.replace(/\s+/g, ' ')
			.trim();

		let motivo: EnlaceSospechoso['motivo'] | null = null;

		const hostTexto = hostDelTexto(texto);
		if (hostTexto) {
			const delTexto = dominioRegistrable(hostTexto);
			const delHref = dominioRegistrable(host);
			if (delTexto && delHref && delTexto !== delHref) {
				motivo = 'mismatch';
			}
		}
		// El punycode se marca aunque el texto no prometa nada: un host `xn--` es
		// un riesgo por sí mismo. El mismatch manda si se dan los dos.
		if (!motivo && esPunycode(host)) {
			motivo = 'punycode';
		}

		if (!motivo) continue;

		const clave = `${motivo}|${texto}|${host}`;
		if (vistos.has(clave)) continue;
		vistos.add(clave);

		sospechosos.push({
			texto: texto.length > 120 ? `${texto.slice(0, 117)}…` : texto,
			host,
			motivo,
		});
	}

	return sospechosos;
}
