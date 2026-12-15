/**
 * Enlaces engañosos en un correo con formato. vasak-mail#96.
 *
 * Se marca un texto que nombra un dominio distinto del destino, y un host
 * punycode. Un texto que no promete ningún sitio no se marca.
 */

import { describe, expect, test } from 'bun:test';
import { enlacesEngañosos } from '@/tools/enlaces';

const a = (href: string, texto: string) => `<p><a href="${href}">${texto}</a></p>`;

describe('enlacesEngañosos: dominio que no coincide', () => {
	test('el texto nombra un sitio y el href va a otro: se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com/x', 'www.banco.com'))).toEqual([
			{ texto: 'www.banco.com', host: 'evil.com', motivo: 'mismatch' },
		]);
	});

	test('un texto con ruta o con esquema también cuenta como dominio nombrado', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'tu-banco.com/login'))[0]?.motivo).toBe(
			'mismatch',
		);
		expect(enlacesEngañosos(a('https://evil.com', 'https://tu-banco.com'))[0]?.motivo).toBe(
			'mismatch',
		);
	});

	test('un texto sin dominio («Ver factura», «hacé clic acá») no se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'Ver factura'))).toEqual([]);
		expect(enlacesEngañosos(a('https://evil.com', 'hacé clic acá'))).toEqual([]);
	});

	test('otro subdominio del mismo dominio registrable no se marca', () => {
		expect(enlacesEngañosos(a('https://banco.com/x', 'login.banco.com'))).toEqual([]);
		expect(enlacesEngañosos(a('https://www.banco.com/x', 'banco.com'))).toEqual([]);
	});

	test('con sufijo doble, el mismo dominio no se marca y otro dominio sí', () => {
		expect(enlacesEngañosos(a('https://banco.com.ar/x', 'banco.com.ar'))).toEqual([]);
		expect(enlacesEngañosos(a('https://www.banco.com.ar/x', 'app.banco.com.ar'))).toEqual([]);
		// Mirando sólo `com.ar` se confundirían dos sitios distintos.
		expect(enlacesEngañosos(a('https://otro.com.ar/x', 'banco.com.ar'))[0]?.motivo).toBe(
			'mismatch',
		);
	});

	test('las entidades y las etiquetas dentro del texto se resuelven', () => {
		const html = '<a href="https://evil.com/?a=1&amp;b=2"><b>www.</b>banco.com</a>';
		expect(enlacesEngañosos(html)).toEqual([
			{ texto: 'www.banco.com', host: 'evil.com', motivo: 'mismatch' },
		]);
	});
});

describe('enlacesEngañosos: punycode', () => {
	test('un host xn-- se marca aunque el texto no prometa nada', () => {
		expect(enlacesEngañosos(a('https://xn--pple-43d.com/x', 'Entrar'))).toEqual([
			{ texto: 'Entrar', host: 'xn--pple-43d.com', motivo: 'punycode' },
		]);
	});

	test('si además el texto nombra otro sitio, manda el mismatch', () => {
		expect(enlacesEngañosos(a('https://xn--pple-43d.com/x', 'apple.com'))[0]?.motivo).toBe(
			'mismatch',
		);
	});
});

describe('enlacesEngañosos: lo que se ignora', () => {
	test('mailto, anclas, relativos y otros esquemas no se miran', () => {
		const html = [
			a('mailto:a@evil.com', 'www.banco.com'),
			a('#arriba', 'www.banco.com'),
			a('/ruta', 'www.banco.com'),
			a('javascript:alert(1)', 'www.banco.com'),
		].join('');
		expect(enlacesEngañosos(html)).toEqual([]);
	});

	test('un enlace sin href y un html sin enlaces dan vacío', () => {
		expect(enlacesEngañosos('<a>www.banco.com</a>')).toEqual([]);
		expect(enlacesEngañosos('<p>Hola, sin enlaces</p>')).toEqual([]);
		expect(enlacesEngañosos('')).toEqual([]);
	});

	test('acepta href con comillas simples y sin comillas', () => {
		expect(enlacesEngañosos("<a href='https://evil.com'>banco.com</a>")).toHaveLength(1);
		expect(enlacesEngañosos('<a href=https://evil.com>banco.com</a>')).toHaveLength(1);
	});
});

describe('enlacesEngañosos: dedup, tope y recorte', () => {
	test('el mismo enlace repetido se lista una sola vez', () => {
		const html = a('https://evil.com', 'banco.com').repeat(3);
		expect(enlacesEngañosos(html)).toHaveLength(1);
	});

	test('se listan 10 como mucho', () => {
		const html = Array.from({ length: 15 }, (_, i) => a(`https://evil${i}.com`, 'banco.com')).join(
			'',
		);
		expect(enlacesEngañosos(html)).toHaveLength(10);
	});

	test('un texto largo se recorta a 120 caracteres', () => {
		const largo = `${'x'.repeat(200)}.com`;
		const [uno] = enlacesEngañosos(a('https://evil.com', largo));
		expect(uno?.texto).toHaveLength(118);
		expect(uno?.texto.endsWith('…')).toBe(true);
	});
});

describe('enlacesEngañosos: limpieza del texto visible', () => {
	test('el texto nunca conserva «<» ni «>» aunque lleve etiquetas anidadas o a medias', () => {
		const payload = 'banco.com/<scr<script>ipt><script';
		const resultado = enlacesEngañosos(a('https://evil.com', payload));

		// El enlace se sigue detectando.
		expect(resultado).toHaveLength(1);
		expect(resultado[0]?.motivo).toBe('mismatch');
		expect(resultado[0]?.host).toBe('evil.com');

		// Y el texto no puede arrastrar ningún fragmento de etiqueta.
		const texto = resultado[0]?.texto ?? '';
		expect(texto).not.toContain('<');
		expect(texto).not.toContain('>');
		expect(texto).not.toContain('<script');
	});
});

describe('enlacesEngañosos: destino sin dominio registrable', () => {
	test('un texto que nombra un dominio y un href a una IP cruda (IPv4 o IPv6) se marca', () => {
		const ipv4 = enlacesEngañosos(a('https://185.2.3.4/', 'banco.com.ar'));
		expect(ipv4).toHaveLength(1);
		expect(ipv4[0]?.motivo).toBe('mismatch');
		expect(ipv4[0]?.host).toBe('185.2.3.4');

		const ipv6 = enlacesEngañosos(a('https://[2001:db8::1]/', 'banco.com.ar'));
		expect(ipv6).toHaveLength(1);
		expect(ipv6[0]?.motivo).toBe('mismatch');
		expect(ipv6[0]?.host).toBe('[2001:db8::1]');
	});
});

describe('enlacesEngañosos: IDN en el texto visible', () => {
	test('un dominio con letras no ASCII en el texto y un href a otro host se marca', () => {
		const resultado = enlacesEngañosos(a('https://evil.com/x', 'bücher.de'));
		expect(resultado).toHaveLength(1);
		expect(resultado[0]?.motivo).toBe('mismatch');
		expect(resultado[0]?.host).toBe('evil.com');
	});

	test('otro IDN con cedilla («façade.com») apuntando a un host ajeno se marca', () => {
		const resultado = enlacesEngañosos(a('https://evil.com', 'façade.com'));
		expect(resultado).toHaveLength(1);
		expect(resultado[0]?.motivo).toBe('mismatch');
		expect(resultado[0]?.host).toBe('evil.com');
	});

	test('un IDN en el texto con ruta («bücher.de/login») también cuenta como dominio nombrado', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'bücher.de/login'))[0]?.motivo).toBe(
			'mismatch',
		);
	});

	// Matiz: el href a un dominio IDN real siempre llega normalizado a punycode
	// (`xn--…`), y el punycode se avisa por sí solo. Por eso el aviso que queda
	// con el mismo dominio no es 'mismatch' sino 'punycode': lo que se prueba es
	// que NO haya falso mismatch, no que la lista esté vacía.
	test('el IDN del texto y un href al mismo dominio no es mismatch (queda el aviso punycode)', () => {
		const resultado = enlacesEngañosos(a('https://xn--bcher-kva.de/libros', 'bücher.de'));
		expect(resultado.map((r) => r.motivo)).not.toContain('mismatch');
		expect(resultado[0]?.motivo).toBe('punycode');
	});

	test('un subdominio del mismo dominio registrable IDN no es mismatch', () => {
		const resultado = enlacesEngañosos(a('https://shop.xn--bcher-kva.de/x', 'bücher.de'));
		expect(resultado.map((r) => r.motivo)).not.toContain('mismatch');
	});

	// Forma descompuesta (NFD) del mismo dominio: la `u` base más la diéresis
	// combinante U+0308, que es una Mark (`\p{M}`) y no una Letter. Se escribe con
	// el escape para que la marca combinante quede inequívoca.
	test('un IDN en forma descompuesta (NFD) en el texto y un href ajeno se marca', () => {
		const resultado = enlacesEngañosos(a('https://evil.com/x', 'bu\u0308cher.de'));
		expect(resultado).toHaveLength(1);
		expect(resultado[0]?.motivo).toBe('mismatch');
		expect(resultado[0]?.host).toBe('evil.com');
	});

	test('un dominio en un alfabeto con marcas combinantes («हिन्दी.com») y un href ajeno se marca', () => {
		const resultado = enlacesEngañosos(a('https://evil.com', '\u0939\u093F\u0928\u094D\u0926\u0940.com'));
		expect(resultado).toHaveLength(1);
		expect(resultado[0]?.motivo).toBe('mismatch');
	});

	test('la forma descompuesta y la precompuesta dan el mismo resultado con el mismo dominio', () => {
		const href = 'https://xn--bcher-kva.de/x';
		const nfd = enlacesEngañosos(a(href, 'bu\u0308cher.de'));
		const nfc = enlacesEngañosos(a(href, 'b\u00FCcher.de'));
		expect(nfd.map((r) => r.motivo)).not.toContain('mismatch');
		expect(nfd.map((r) => [r.motivo, r.host])).toEqual(nfc.map((r) => [r.motivo, r.host]));
	});

	test('un texto con punto y acento que no es dominio («Sr.García») no se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'Sr.García'))).toEqual([]);
	});

	test('un decimal o una versión («v1.2») no se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'v1.2'))).toEqual([]);
	});

	test('una palabra IDN sin punto («münchen») no se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'münchen'))).toEqual([]);
	});

	test('una frase con acentos («Ver la factura acá») no se marca', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'Ver la factura acá'))).toEqual([]);
	});

	test('una dirección de correo como texto («contacto@banco.com») no se toma por un host', () => {
		expect(enlacesEngañosos(a('https://evil.com', 'contacto@banco.com'))).toEqual([]);
	});
});
