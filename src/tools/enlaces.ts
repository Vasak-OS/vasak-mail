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
 * Sufijos públicos de dos niveles que hay que mirar como uno solo, para que
 * `banco.com.ar` ↔ `banco.com.ar` no se marque por comparar sólo `com.ar`. **No
 * es la lista completa** (la PSL real tiene miles): es una aproximación con los
 * más comunes.
 *
 * El costo de que falte un sufijo es un **aviso de menos**, no de más: dos
 * dominios registrables distintos bajo un sufijo que no esté acá —`banco.co.in`
 * vs `fraude.co.in`— colapsan los dos a `co.in` y se leen iguales, así que un
 * mismatch real de esa clase de ccTLD **no se marca**. Es un falso negativo
 * tolerable porque el aviso es informativo (el cuerpo va en un iframe sellado y
 * los enlaces no navegan), no una barrera que se saltee. El arreglo de fondo es
 * usar una PSL real; queda como seguimiento.
 */
const SUFIJOS_DOBLES: ReadonlySet<string> = new Set([
	// LATAM, donde está la mayoría de quienes usan el sistema.
	'com.ar',
	'net.ar',
	'org.ar',
	'gob.ar',
	'com.br',
	'com.mx',
	'com.uy',
	'com.co',
	'com.pe',
	'com.cl',
	'com.ve',
	'com.bo',
	'com.py',
	'com.ec',
	// Otros de segundo nivel muy comunes.
	'com.au',
	'co.uk',
	'org.uk',
	'gov.uk',
	'ac.uk',
	'co.jp',
	'ne.jp',
	'co.nz',
	'co.za',
	'co.in',
	'co.il',
	'co.kr',
	'com.es',
	'com.tr',
	'com.cn',
	'com.hk',
	'com.tw',
	'com.sg',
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
	// Un host pelado, con o sin ruta: `tu-banco.com`, `bücher.de/login`. La clase
	// de caracteres admite letras de cualquier alfabeto (`\p{L}`) y marcas
	// combinantes (`\p{M}`), no sólo ASCII, para reconocer un dominio
	// internacionalizado (IDN) en el texto visible —también en forma descompuesta,
	// `bu` + U+0308, donde la diéresis es una marca y no una letra, que `URL`
	// normaliza al mismo punycode que la forma precompuesta—; un `@`, un espacio o
	// un `:` siguen quedando afuera igual que antes, así un correo o una frase
	// cualquiera no se toman por un host.
	const m = limpio.match(/^([\p{L}\p{M}0-9-]+(?:\.[\p{L}\p{M}0-9-]+)+)(?:[/?#].*)?$/u);
	if (!m) return null;
	// Se normaliza con `URL` (antepone `https://`): el constructor pasa el IDN a su
	// forma punycode (`bücher.de` → `xn--bcher-kva.de`), la misma en la que
	// `hostDeHref` entrega el host del destino, para que `dominioRegistrable` los
	// compare con el mismo criterio. Reusa esa normalización en vez de repetirla.
	const host = hostDeHref(`https://${m[1]}`);
	if (!host) return null;
	// Tiene que terminar en un TLD de letras: descarta `v1.2` y un host todo-IDN
	// cuyo TLD quede en punycode (`xn--…`, con dígitos). `.zip` es un TLD real, así
	// que se exige al menos un punto y un TLD de 2+ letras, no una lista.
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

/**
 * Si el host de un `href` es una IP cruda, no un nombre de dominio. `URL`
 * devuelve la IPv6 entre corchetes (`[2001:db8::1]`) y la IPv4 como cuatro
 * grupos de dígitos.
 *
 * Importa porque una IP cruda no tiene dominio registrable: sin esto, un destino
 * IPv6 colapsa a dominio vacío y el mismatch se suprime (un `<a>` que dice
 * «banco.com» y apunta a `[2001:db8::1]` no avisaría). La IPv4 caía por otro
 * lado —sus dos últimos octetos se leían como un dominio registrable falso—,
 * pero eso es frágil; acá se la reconoce de frente.
 */
function esIpLiteral(host: string): boolean {
	if (host.startsWith('[') && host.endsWith(']')) return true;
	return /^\d{1,3}(?:\.\d{1,3}){3}$/.test(host);
}

const ANCLA = /<a\b([^>]*?)>([\s\S]*?)<\/a>/gi;
const HREF = /\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/i;

/**
 * El texto visible del interior de un `<a>`: sin etiquetas y **sin ningún `<` ni
 * `>`**.
 *
 * No se quitan las etiquetas con una expresión que las reemplaza. Esa clase de
 * limpieza —quitar la subcadena `<…>`— es evadible (`<scr<script>ipt>` reensambla
 * `<script>`, una etiqueta sin cerrar sobrevive) y el análisis estático la marca.
 * Acá:
 *
 * 1. Se parte el texto en cada `<`. De cada trozo salvo el primero se descarta lo
 *    que va hasta el `>` que cierra la etiqueta; lo que sigue es texto. Un `<` sin
 *    su `>` era una etiqueta a medias al final y se descarta entero. Por
 *    construcción no sobrevive ningún `<`.
 * 2. Se decodifican las entidades (un `&lt;` que el remitente puso para mostrar un
 *    `<` literal se vuelve `<`).
 * 3. Se **borran** los `<` y `>` sueltos que hayan quedado (p. ej. uno que salga
 *    de una entidad). Es borrado de un carácter, no de una subcadena: sin un `<`,
 *    el resultado no puede contener `<script` ni a medias.
 *
 * El texto es para detectar el host que nombra y para mostrarse (Vue escapa la
 * interpolación igual): no se inserta como HTML en ningún lado.
 */
function textoVisible(interior: string): string {
	const trozos = interior.split('<');
	let texto = trozos[0];
	for (let i = 1; i < trozos.length; i++) {
		const cierre = trozos[i].indexOf('>');
		if (cierre >= 0) texto += trozos[i].slice(cierre + 1);
	}
	return desescapar(texto).replace(/[<>]/g, ' ').replace(/\s+/g, ' ').trim();
}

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

		const texto = textoVisible(interior);

		let motivo: EnlaceSospechoso['motivo'] | null = null;

		const hostTexto = hostDelTexto(texto);
		if (hostTexto) {
			const delTexto = dominioRegistrable(hostTexto);
			const delHref = dominioRegistrable(host);
			// El texto visible nombra un dominio. Si el destino tiene dominio
			// registrable, se comparan esos (un subdominio del mismo sitio no se
			// marca). Si el destino es una IP cruda o un host sin dominio
			// registrable —una sola etiqueta, un host de intranet—, nunca puede
			// ser el sitio que el texto promete: es mismatch directo. Ése era el
			// hueco: `banco.com` apuntando a una IP no avisaba.
			if (delTexto) {
				if (esIpLiteral(host) || !delHref) {
					motivo = 'mismatch';
				} else if (delTexto !== delHref) {
					motivo = 'mismatch';
				}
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
