/**
 * Qué se dice de un mensaje firmado o cifrado, y qué adjuntos se ven.
 *
 * La regla que ordena todo es no decir más de lo que se sabe (`tools/smime.ts`):
 * el distintivo positivo («de confianza») se afirma sólo con `valid === true`
 * **y** firmante (vasak-mail#109); cualquier otra cosa con firma es «no
 * verificada», y sin firma no se afirma nada.
 */

import { describe, expect, test } from 'bun:test';
import type { Adjunto } from '@/composables/use-correo';
import { describeSmime, type SmimeStatus, visibleAttachments } from '@/tools/smime';

function status(cambios: Partial<SmimeStatus> = {}): SmimeStatus {
	return { valid: false, signer: null, encryption: null, ...cambios };
}

function adjunto(parte: string, nombre: string, tipo: string): Adjunto {
	return { parte, nombre, tipo };
}

const FIRMA = adjunto('2', 'smime.p7s', 'application/pkcs7-signature');
const SOBRE = adjunto('1', 'smime.p7m', 'application/pkcs7-mime');
const FACTURA = adjunto('3', 'factura.pdf', 'application/pdf');

describe('describeSmime: sin estado del servicio (lectura en vivo)', () => {
	test('sin `smime` y sin sobre, el mensaje se ve como uno cualquiera', () => {
		for (const sin of [null, undefined]) {
			expect(describeSmime(sin, [FACTURA])).toEqual({
				signer: null,
				signature: null,
				encryption: null,
				bodyHidden: false,
			});
		}
	});

	test('sin `smime` pero con un sobre pkcs7-mime, el cuerpo no se dibuja y no es una alarma', () => {
		for (const tipo of ['application/pkcs7-mime', 'application/x-pkcs7-mime']) {
			const view = describeSmime(null, [adjunto('1', 'smime.p7m', tipo)]);

			expect(view.encryption).toBe('pending');
			expect(view.bodyHidden).toBe(true);
			expect(view.signer).toBeNull();
			expect(view.signature).toBeNull();
		}
	});

	test('el tipo del sobre se reconoce con parámetros y en mayúsculas', () => {
		const view = describeSmime(undefined, [
			adjunto('1', 'x', 'Application/PKCS7-Mime; smime-type=enveloped-data; name=smime.p7m'),
		]);

		expect(view.encryption).toBe('pending');
	});

	test('una firma suelta sola (multipart/signed) no es un sobre', () => {
		expect(describeSmime(undefined, [FIRMA]).encryption).toBeNull();
	});
});

describe('describeSmime: la tabla de estados', () => {
	const casos: Array<[string, SmimeStatus, ReturnType<typeof describeSmime>]> = [
		[
			'ni firmado ni cifrado',
			status(),
			{ signer: null, signature: null, encryption: null, bodyHidden: false },
		],
		[
			'firmado',
			status({ signer: 'ana@ejemplo.org' }),
			{ signer: 'ana@ejemplo.org', signature: 'untrusted', encryption: null, bodyHidden: false },
		],
		[
			'cifrado y abierto',
			status({ encryption: 'opened' }),
			{ signer: null, signature: null, encryption: 'opened', bodyHidden: false },
		],
		[
			'cifrado y no se pudo abrir: el cuerpo no se dibuja',
			status({ encryption: 'unavailable' }),
			{ signer: null, signature: null, encryption: 'unavailable', bodyHidden: true },
		],
		[
			'firmado y cifrado abierto (las dos cosas a la vez)',
			status({ signer: 'ana@ejemplo.org', encryption: 'opened' }),
			{ signer: 'ana@ejemplo.org', signature: 'untrusted', encryption: 'opened', bodyHidden: false },
		],
		[
			'firmado y cifrado sin poder abrir',
			status({ signer: 'ana@ejemplo.org', encryption: 'unavailable' }),
			{ signer: 'ana@ejemplo.org', signature: 'untrusted', encryption: 'unavailable', bodyHidden: true },
		],
	];

	for (const [titulo, entrada, esperado] of casos) {
		test(titulo, () => {
			expect(describeSmime(entrada, [])).toEqual(esperado);
		});
	}

	test('firmante y `valid: true`: la firma es «de confianza»', () => {
		const view = describeSmime(status({ valid: true, signer: 'ana@ejemplo.org' }), []);

		expect(view.signature).toBe('trusted');
		expect(view.signer).toBe('ana@ejemplo.org');
	});

	test('firmante y `valid: false`: la firma es «no verificada»', () => {
		const view = describeSmime(status({ valid: false, signer: 'ana@ejemplo.org' }), []);

		expect(view.signature).toBe('untrusted');
		expect(view.signer).toBe('ana@ejemplo.org');
	});

	test('`valid` cambia el veredicto y sólo el veredicto', () => {
		const confiable = describeSmime(status({ valid: true, signer: 'ana@ejemplo.org' }), []);
		const noConfiable = describeSmime(status({ valid: false, signer: 'ana@ejemplo.org' }), []);

		expect(confiable).toEqual({ ...noConfiable, signature: 'trusted' });
	});

	test('sin firmante no hay veredicto, tenga o no `valid: true`', () => {
		for (const valid of [true, false]) {
			const view = describeSmime(status({ valid, signer: null }), []);

			expect(view.signer).toBeNull();
			expect(view.signature).toBeNull();
		}
	});

	test('`valid: true` sin firmante nunca inventa un «de confianza», ni con firmante vacío', () => {
		for (const signer of [null, '', '   ']) {
			const view = describeSmime(status({ valid: true, signer }), []);

			expect(view.signature).toBeNull();
			expect(view.signature).not.toBe('trusted');
		}
	});

	test('un `valid` que no es el booleano `true` nunca da «de confianza»', () => {
		// Un «confiable» falso sería grave: se exige `=== true`, no un valor truthy.
		const raros = [1, 'true', 'yes', {}, [], 2] as unknown[];
		for (const valid of raros) {
			const view = describeSmime(
				status({ valid: valid as boolean, signer: 'ana@ejemplo.org' }),
				[]
			);

			expect(view.signature).toBe('untrusted');
		}
	});

	test('un `valid` ausente o nulo con firmante es «no verificada»', () => {
		for (const valid of [undefined, null, 0, '']) {
			const view = describeSmime(
				status({ valid: valid as unknown as boolean, signer: 'ana@ejemplo.org' }),
				[]
			);

			expect(view.signature).toBe('untrusted');
		}
	});

	test('el firmante se recorta y el veredicto sigue siendo el correcto', () => {
		const confiable = describeSmime(status({ valid: true, signer: '  ana@ejemplo.org ' }), []);
		const noConfiable = describeSmime(status({ valid: false, signer: '  ana@ejemplo.org ' }), []);

		expect(confiable).toMatchObject({ signer: 'ana@ejemplo.org', signature: 'trusted' });
		expect(noConfiable).toMatchObject({ signer: 'ana@ejemplo.org', signature: 'untrusted' });
	});

	test('el veredicto es independiente del cifrado', () => {
		for (const encryption of ['opened', 'unavailable', null] as const) {
			const view = describeSmime(
				status({ valid: true, signer: 'ana@ejemplo.org', encryption }),
				[]
			);

			expect(view.signature).toBe('trusted');
		}
	});

	test('`signature` no es nulo exactamente cuando `signer` no lo es', () => {
		const entradas = [
			status(),
			status({ valid: true }),
			status({ signer: 'ana@ejemplo.org' }),
			status({ valid: true, signer: 'ana@ejemplo.org' }),
			status({ signer: '  ' }),
			status({ valid: true, signer: '  ' }),
		];
		for (const entrada of entradas) {
			const view = describeSmime(entrada, []);

			expect(view.signature !== null).toBe(view.signer !== null);
		}
	});

	test('la rama sin estado del servicio (lectura en vivo) nunca da «de confianza»', () => {
		for (const adjuntos of [[], [FACTURA], [FIRMA], [SOBRE], [FIRMA, SOBRE]]) {
			for (const sin of [null, undefined]) {
				expect(describeSmime(sin, adjuntos).signature).toBeNull();
			}
		}
	});

	test('sin firmante (`signer: null`) no hay distintivo de firma', () => {
		expect(describeSmime(status({ signer: null }), []).signer).toBeNull();
	});

	test('un firmante vacío o de espacios es lo mismo que ninguno, y el real se recorta', () => {
		expect(describeSmime(status({ signer: '' }), []).signer).toBeNull();
		expect(describeSmime(status({ signer: '   ' }), []).signer).toBeNull();
		expect(describeSmime(status({ signer: '  ana@ejemplo.org ' }), []).signer).toBe(
			'ana@ejemplo.org'
		);
	});

	test('`encryption: null` es sin cifrado', () => {
		const view = describeSmime(status({ signer: 'ana@ejemplo.org', encryption: null }), []);

		expect(view.encryption).toBeNull();
		expect(view.bodyHidden).toBe(false);
	});

	test('`encryption: "other"` se trata como «no se pudo abrir» y oculta el cuerpo', () => {
		const view = describeSmime(status({ encryption: 'other' }), []);

		expect(view.encryption).toBe('unavailable');
		expect(view.bodyHidden).toBe(true);
	});

	test('un valor de cifrado que no existe hoy también es «no se pudo abrir»', () => {
		// El servicio puede agregar un estado mañana: tiene que fallar cerrado.
		const raro = status({ encryption: 'algo-nuevo' as unknown as SmimeStatus['encryption'] });
		const view = describeSmime(raro, []);

		expect(view.encryption).toBe('unavailable');
		expect(view.bodyHidden).toBe(true);
	});

	test('con estado del servicio, un sobre entre los adjuntos no lo pisa', () => {
		// `opened`: el cuerpo es el descifrado, aunque el sobre siga como adjunto.
		const view = describeSmime(status({ encryption: 'opened' }), [SOBRE]);

		expect(view).toEqual({
			signer: null,
			signature: null,
			encryption: 'opened',
			bodyHidden: false,
		});
	});
});

describe('visibleAttachments', () => {
	test('saca la firma suelta por su tipo', () => {
		expect(visibleAttachments([FACTURA, FIRMA])).toEqual([FACTURA]);
	});

	test('reconoce también el tipo x-pkcs7-signature, con parámetros y mayúsculas', () => {
		const visibles = visibleAttachments([
			adjunto('1', 'a', 'application/x-pkcs7-signature'),
			adjunto('2', 'b', 'Application/PKCS7-Signature; name=smime.p7s'),
			FACTURA,
		]);

		expect(visibles).toEqual([FACTURA]);
	});

	test('filtra por TIPO y no por nombre: la firma con otro nombre también se saca', () => {
		const otroNombre = adjunto('2', 'firma-de-ana.bin', 'application/pkcs7-signature');

		expect(visibleAttachments([otroNombre, FACTURA])).toEqual([FACTURA]);
	});

	test('filtra por TIPO y no por nombre: un archivo llamado smime.p7s de otro tipo se queda', () => {
		const impostor = adjunto('2', 'smime.p7s', 'application/pdf');

		expect(visibleAttachments([impostor, FACTURA])).toEqual([impostor, FACTURA]);
	});

	test('conserva el sobre (p7m): en un cifrado sin abrir es la única salida', () => {
		expect(visibleAttachments([SOBRE, FIRMA])).toEqual([SOBRE]);
		expect(visibleAttachments([adjunto('1', 'smime.p7m', 'application/x-pkcs7-mime')])).toHaveLength(1);
	});

	test('sin adjuntos devuelve una lista vacía y no toca el orden de los demás', () => {
		expect(visibleAttachments([])).toEqual([]);
		expect(visibleAttachments([FACTURA, FIRMA, SOBRE])).toEqual([FACTURA, SOBRE]);
	});
});
