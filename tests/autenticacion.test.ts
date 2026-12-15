/**
 * Qué se dice de la autenticación del remitente (SPF/DKIM/DMARC). vasak-mail#96.
 *
 * Lo valioso es el aviso cuando DMARC falla; un `pass` sólo informa, y lo que no
 * alcanza para afirmar queda en «unknown» (no se alarma ni se tranquiliza).
 */

import { describe, expect, test } from 'bun:test';
import { type AuthResult, type AuthView, describeAutenticacion } from '@/tools/autenticacion';

describe('describeAutenticacion: sospechoso', () => {
	test('un DMARC fallido es sospechoso aunque SPF y DKIM pasen', () => {
		const vista = describeAutenticacion({ spf: 'pass', dkim: 'pass', dmarc: 'fail' });
		expect(vista.verdict).toBe('suspicious');
		expect(vista.dmarc).toBe('fail');
	});

	test('sin DMARC, SPF fallido y sin DKIM es sospechoso', () => {
		expect(describeAutenticacion({ spf: 'fail', dkim: null }).verdict).toBe('suspicious');
		expect(describeAutenticacion({ spf: 'fail', dkim: 'none' }).verdict).toBe('suspicious');
	});

	test('sin DMARC, SPF fallido pero DKIM que pasa no alarma (reenvío)', () => {
		expect(describeAutenticacion({ spf: 'fail', dkim: 'pass' }).verdict).not.toBe('suspicious');
	});

	test('con DMARC presente y sin fallar, un SPF fallido no es sospechoso', () => {
		expect(describeAutenticacion({ spf: 'fail', dkim: null, dmarc: 'none' }).verdict).toBe(
			'unknown',
		);
	});
});

describe('describeAutenticacion: lo que pasa no se afirma', () => {
	test('un DMARC que pasa no da distintivo: el veredicto es «unknown»', () => {
		const vista = describeAutenticacion({ dmarc: 'pass' });
		expect(vista.verdict).toBe('unknown');
		expect(vista.dmarc).toBe('pass');
	});

	test('SPF y DKIM que pasan, sin DMARC, tampoco dan distintivo', () => {
		expect(describeAutenticacion({ spf: 'pass', dkim: 'pass' }).verdict).toBe('unknown');
	});

	test('nada de lo que pasa devuelve otra cosa que «suspicious» o «unknown»', () => {
		const resultados: AuthResult[] = ['pass', 'fail', 'softfail', 'neutral', 'none', 'other'];
		const permitidos = new Set(['suspicious', 'unknown']);
		for (const spf of resultados)
			for (const dkim of resultados)
				for (const dmarc of [null, ...resultados])
					expect(permitidos.has(describeAutenticacion({ spf, dkim, dmarc }).verdict)).toBe(true);
	});
});

describe('describeAutenticacion: sin información', () => {
	test('null, undefined y un objeto vacío son «unknown» con todo en null', () => {
		const vacio: AuthView = { verdict: 'unknown', spf: null, dkim: null, dmarc: null };
		expect(describeAutenticacion(null)).toEqual(vacio);
		expect(describeAutenticacion(undefined)).toEqual(vacio);
		expect(describeAutenticacion({})).toEqual(vacio);
	});

	test('un resultado desconocido se normaliza a «other» y no concluye', () => {
		const vista = describeAutenticacion({
			spf: 'algo-nuevo' as AuthResult,
			dkim: 'pass',
			dmarc: 'raro' as AuthResult,
		});
		expect(vista.spf).toBe('other');
		expect(vista.dmarc).toBe('other');
		expect(vista.dkim).toBe('pass');
		expect(vista.verdict).toBe('unknown');
	});

	test('los resultados conocidos se conservan tal cual', () => {
		const vista = describeAutenticacion({ spf: 'softfail', dkim: 'neutral', dmarc: 'temperror' });
		expect([vista.spf, vista.dkim, vista.dmarc]).toEqual(['softfail', 'neutral', 'temperror']);
		expect(vista.verdict).toBe('unknown');
	});
});

describe('describeAutenticacion: remitente autenticado (vasak-mail#101)', () => {
	const PASA = { spf: 'pass', dkim: 'pass', dmarc: 'pass' } as const;
	const veredicto = (authserv_id: string | null | undefined, trusted?: string | null) =>
		describeAutenticacion({ ...PASA, authserv_id }, trusted).verdict;

	test('con DMARC que pasa y el mismo authserv-id (otra caja ASCII) se afirma autenticado', () => {
		expect(veredicto('MX.Google.com', 'mx.google.com')).toBe('authenticated');
		expect(veredicto('mx.google.com', 'MX.GOOGLE.COM')).toBe('authenticated');
		expect(veredicto('mx.google.com', 'mx.google.com')).toBe('authenticated');
	});

	test('sin authserv-id de confianza configurado nunca se afirma', () => {
		expect(veredicto('mx.google.com', '')).toBe('unknown');
		expect(veredicto('mx.google.com', undefined)).toBe('unknown');
		expect(veredicto('mx.google.com', null)).toBe('unknown');
		expect(veredicto('mx.google.com', '   ')).toBe('unknown');
		// Sin el segundo argumento, como llaman las pruebas y los usos viejos.
		expect(describeAutenticacion({ ...PASA, authserv_id: 'mx.google.com' }).verdict).toBe(
			'unknown',
		);
	});

	test('sin authserv-id observado nunca se afirma', () => {
		expect(veredicto('', 'mx.google.com')).toBe('unknown');
		expect(veredicto(null, 'mx.google.com')).toBe('unknown');
		expect(veredicto(undefined, 'mx.google.com')).toBe('unknown');
		expect(veredicto('   ', 'mx.google.com')).toBe('unknown');
		// Dos vacíos no coinciden.
		expect(veredicto('', '')).toBe('unknown');
		expect(veredicto('  ', '  ')).toBe('unknown');
	});

	test('un authserv-id observado distinto del de confianza no se afirma', () => {
		expect(veredicto('mx.evil.test', 'mx.google.com')).toBe('unknown');
		expect(veredicto('mx.google.com.evil.test', 'mx.google.com')).toBe('unknown');
		expect(veredicto('google.com', 'mx.google.com')).toBe('unknown');
	});

	test('los extremos en blanco se recortan pero lo de adentro se compara literal', () => {
		expect(veredicto('  mx.google.com ', 'mx.google.com')).toBe('authenticated');
		expect(veredicto('mx.google .com', 'mx.google.com')).toBe('unknown');
	});

	test('la comparación no fabrica coincidencias con pliegues de Unicode ni puntos', () => {
		// Punto final.
		expect(veredicto('mx.google.com.', 'mx.google.com')).toBe('unknown');
		expect(veredicto('mx.google.com', 'mx.google.com.')).toBe('unknown');
		// Kelvin (U+212A) se pliega a «k» con toLowerCase: no debe coincidir.
		expect(veredicto('Kx.example.com', 'kx.example.com')).toBe('unknown');
		// İ (U+0130) tampoco.
		expect(veredicto('İmap.example.com', 'imap.example.com')).toBe('unknown');
		// Homóglifo: «ο» griega (U+03BF) en lugar de «o».
		expect(veredicto('mx.gοοgle.com', 'mx.google.com')).toBe('unknown');
	});

	test('DMARC es estricto: SPF y/o DKIM que pasan no alcanzan sin DMARC en pass', () => {
		const confianza = 'mx.google.com';
		for (const dmarc of [undefined, null, 'none', 'neutral', 'softfail', 'temperror'] as const) {
			for (const [spf, dkim] of [
				['pass', 'pass'],
				['pass', null],
				[null, 'pass'],
			] as const) {
				const vista = describeAutenticacion(
					{ authserv_id: 'mx.google.com', spf, dkim, dmarc },
					confianza,
				);
				expect(vista.verdict).toBe('unknown');
			}
		}
	});

	test('un DMARC fallido es sospechoso aunque el authserv-id coincida', () => {
		const vista = describeAutenticacion(
			{ authserv_id: 'mx.google.com', spf: 'pass', dkim: 'pass', dmarc: 'fail' },
			'mx.google.com',
		);
		expect(vista.verdict).toBe('suspicious');
	});

	test('lo sospechoso gana sobre la coincidencia del authserv-id (sin DMARC, SPF fallido)', () => {
		const vista = describeAutenticacion(
			{ authserv_id: 'mx.google.com', spf: 'fail', dkim: null },
			'mx.google.com',
		);
		expect(vista.verdict).toBe('suspicious');
	});

	test('sin autenticación no se afirma nada', () => {
		expect(describeAutenticacion(null, 'mx.google.com').verdict).toBe('unknown');
		expect(describeAutenticacion(undefined, 'mx.google.com').verdict).toBe('unknown');
	});
});
