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
