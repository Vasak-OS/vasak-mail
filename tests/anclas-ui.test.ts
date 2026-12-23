import { afterAll, afterEach, beforeAll, describe, expect, setDefaultTimeout, test } from 'bun:test';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import I18n, { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import SmimeTrustAnchorsCard from '@/components/mail/SmimeTrustAnchorsCard.vue';
import type { Cuenta } from '@/composables/use-correo';
import { CATALOGO, contestar, fallar, invocaciones, olvidarFallo, olvidarTodo } from './dobles';

// Compilar los `.vue` la primera vez pasa los cinco segundos de fábrica.
setDefaultTimeout(60_000);

const LOAD = 'plugin:i18n|load_translations';
const LIST = 'listar_anclas_smime';
const TRUST = 'confiar_ancla_smime';
const DISTRUST = 'desconfiar_ancla_smime';
const IMPORT = 'importar_ancla_smime';
const REASK = 'request_mail_access_again';
const DIALOG = 'plugin:dialog|open';

/** `{ smime: { cifrado: 'x' } }` → `{ 'smime.cifrado': 'x' }`, como lo da el plugin. */
function flatten(tree: Record<string, unknown>, prefix = ''): Record<string, string> {
	const out: Record<string, string> = {};
	for (const [key, value] of Object.entries(tree)) {
		const path = prefix ? `${prefix}.${key}` : key;
		if (value && typeof value === 'object') Object.assign(out, flatten(value as Record<string, unknown>, path));
		else out[path] = String(value);
	}
	return out;
}

let es: Record<string, string> = {};

/** Tira el singleton de i18n y deja el estado del composable reflejando uno vacío. */
function resetI18n() {
	(I18n as unknown as { instance: unknown }).instance = undefined;
	// El composable refleja la instancia en cada `useI18n()`: sin esta llamada
	// el próximo archivo vería los textos resueltos donde espera las claves.
	useI18n();
}

beforeAll(async () => {
	const yaml = Bun.YAML.parse(await Bun.file(`${import.meta.dir}/../src-tauri/locales/es.yml`).text());
	es = flatten(yaml as Record<string, unknown>);
	contestar(LOAD, { es: { ...CATALOGO.es, ...es } });
	resetI18n();
	await I18n.getInstance().load();
});

afterAll(() => {
	// Lo que ven los demás archivos: el catálogo con la clave de prueba y el
	// singleton sin cargar. Sin esto el resultado depende del orden en que Bun
	// recorra los archivos.
	contestar(LOAD, CATALOGO);
	resetI18n();
});

const vistas = new Set<VueWrapper>();

function anotar<T extends VueWrapper>(vista: T): T {
	vistas.add(vista);
	return vista;
}

afterEach(() => {
	for (const vista of vistas) vista.unmount();
	vistas.clear();
	document.body.innerHTML = '';
	olvidarTodo();
	// `olvidarTodo` no toca las respuestas: lo que se contestó acá no pasa al
	// archivo que sigue.
	contestar(LIST, undefined);
	contestar(TRUST, undefined);
	contestar(DISTRUST, undefined);
	contestar(IMPORT, undefined);
	contestar(REASK, undefined);
	contestar(DIALOG, undefined);
});

async function asentar() {
	for (let i = 0; i < 6; i++) await flushPromises();
}

const CUENTA: Cuenta = { account_id: 'a1', display_name: 'ana@ejemplo.org', sin_leer: 0, error: '' };
const RUTA = '/home/ana/Descargas/raiz.pem';

const FUTURO = '2099-06-15T00:00:00Z';
const PASADO = '2001-03-10T00:00:00Z';

const CONFIADA = {
	fingerprint: 'aa11',
	owner: 'CA Uno',
	display_name: 'Raíz Uno',
	not_after: FUTURO,
	trusted: true,
	from_catalog: true,
};
const NO_CONFIADA = {
	fingerprint: 'bb22',
	owner: 'CA Dos',
	display_name: 'Raíz Dos',
	not_after: FUTURO,
	trusted: false,
	from_catalog: true,
};
const PROPIA = {
	fingerprint: 'cc33',
	owner: '',
	display_name: 'CN=Mi organización',
	not_after: FUTURO,
	trusted: true,
	from_catalog: false,
};

function tarjeta(cuenta: Cuenta = CUENTA) {
	return anotar(mount(SmimeTrustAnchorsCard, { props: { cuenta }, attachTo: document.body }));
}

function boton(vista: VueWrapper, texto: string) {
	const found = vista.findAll('button').find((b) => b.text().trim() === texto);
	if (!found) throw new Error(`no hay botón «${texto}»`);
	return found;
}

function hayBoton(vista: VueWrapper, texto: string) {
	return vista.findAll('button').some((b) => b.text().trim() === texto);
}

function fila(vista: VueWrapper, nombre: string) {
	const found = vista.findAll('li').find((li) => li.text().includes(nombre));
	if (!found) throw new Error(`no hay fila «${nombre}»`);
	return found;
}

function filaBoton(vista: VueWrapper, nombre: string, texto: string) {
	const found = fila(vista, nombre)
		.findAll('button')
		.find((b) => b.text().trim() === texto);
	if (!found) throw new Error(`la fila «${nombre}» no tiene botón «${texto}»`);
	return found;
}

function llamadas(comando: string) {
	return invocaciones.filter((i) => i.comando === comando);
}

describe('las anclas S/MIME: qué muestra la tarjeta', () => {
	test('lista cada ancla con el botón que corresponde a su estado', async () => {
		contestar(LIST, [CONFIADA, NO_CONFIADA, PROPIA]);
		const vista = tarjeta();
		await asentar();

		expect(vista.findAll('li')).toHaveLength(3);
		expect(vista.text()).toContain('ana@ejemplo.org');

		// La confiada ofrece desconfiar, y no confiar.
		expect(filaBoton(vista, 'Raíz Uno', es['anclas.desconfiar'])).toBeDefined();
		expect(fila(vista, 'Raíz Uno').findAll('button').some((b) => b.text().trim() === es['anclas.confiar'])).toBe(false);
		// La no confiada, al revés.
		expect(filaBoton(vista, 'Raíz Dos', es['anclas.confiar'])).toBeDefined();
		expect(fila(vista, 'Raíz Dos').findAll('button').some((b) => b.text().trim() === es['anclas.desconfiar'])).toBe(false);
		// La propia se marca como tal; las del catálogo no.
		expect(fila(vista, 'CN=Mi organización').text()).toContain(es['anclas.propia']);
		expect(fila(vista, 'Raíz Uno').text()).not.toContain(es['anclas.propia']);
		expect(fila(vista, 'Raíz Dos').text()).not.toContain(es['anclas.propia']);
	});

	test('pregunta por las anclas de la cuenta de la tarjeta', async () => {
		contestar(LIST, []);
		tarjeta();
		await asentar();

		expect(llamadas(LIST)[0]?.args).toEqual({ accountId: 'a1' });
	});

	test('sin anclas dice que no hay y deja importar la propia', async () => {
		contestar(LIST, []);
		const vista = tarjeta();
		await asentar();

		expect(vista.text()).toContain(es['anclas.vacia']);
		expect(vista.findAll('li')).toHaveLength(0);
		expect(hayBoton(vista, es['anclas.importar'])).toBe(true);
	});

	test('una respuesta que no es una lista se trata como vacía', async () => {
		contestar(LIST, null);
		const vista = tarjeta();
		await asentar();

		expect(vista.text()).toContain(es['anclas.vacia']);
	});

	test('una ancla vencida lo dice, y una vigente dice cuándo vence', async () => {
		contestar(LIST, [
			{ ...CONFIADA, not_after: PASADO },
			{ ...NO_CONFIADA, not_after: FUTURO },
		]);
		const vista = tarjeta();
		await asentar();

		const formato = (iso: string) => new Intl.DateTimeFormat('es', { dateStyle: 'medium' }).format(new Date(iso));
		expect(fila(vista, 'Raíz Uno').text()).toContain(`vencida el ${formato(PASADO)}`);
		expect(fila(vista, 'Raíz Uno').text()).not.toContain('vence el');
		expect(fila(vista, 'Raíz Dos').text()).toContain(`vence el ${formato(FUTURO)}`);
		expect(fila(vista, 'Raíz Dos').text()).not.toContain('vencida');
	});

	test('un error al listar se muestra y la lista queda vacía', async () => {
		fallar(LIST, 'el almacén no está');
		const vista = tarjeta();
		await asentar();

		expect(vista.text()).toContain('el almacén no está');
		expect(vista.findAll('li')).toHaveLength(0);
	});
});

describe('las anclas S/MIME: error de lectura', () => {
	test('con la lectura rota no dice «sin anclas»: muestra el error y ofrece reintentar', async () => {
		fallar(LIST, 'el almacén no está');
		const vista = tarjeta();
		await asentar();

		expect(vista.text()).toContain('el almacén no está');
		expect(vista.text()).not.toContain(es['anclas.vacia']);
		expect(hayBoton(vista, es['anclas.reintentar'])).toBe(true);
	});

	test('«Reintentar» vuelve a leer la lista y nunca repite una mutación', async () => {
		fallar(LIST, 'el almacén no está');
		const vista = tarjeta();
		await asentar();
		const antes = llamadas(LIST).length;

		olvidarFallo(LIST);
		contestar(LIST, [CONFIADA]);
		await boton(vista, es['anclas.reintentar']).trigger('click');
		await asentar();

		expect(llamadas(LIST).length).toBe(antes + 1);
		expect(llamadas(TRUST)).toHaveLength(0);
		expect(llamadas(DISTRUST)).toHaveLength(0);
		expect(llamadas(IMPORT)).toHaveLength(0);
		expect(fila(vista, 'Raíz Uno')).toBeDefined();
		expect(vista.text()).not.toContain('el almacén no está');
		expect(hayBoton(vista, es['anclas.reintentar'])).toBe(false);
	});

	test('una relectura que falla deja visible la lista que ya había', async () => {
		contestar(LIST, [CONFIADA]);
		const vista = tarjeta();
		await asentar();

		// Desconfiar anda, pero la relectura posterior falla.
		fallar(LIST, 'el almacén no está');
		await filaBoton(vista, 'Raíz Uno', es['anclas.desconfiar']).trigger('click');
		await asentar();

		expect(llamadas(DISTRUST)).toHaveLength(1);
		expect(vista.text()).toContain('el almacén no está');
		expect(fila(vista, 'Raíz Uno')).toBeDefined();
		expect(vista.text()).not.toContain(es['anclas.vacia']);
	});
});

describe('las anclas S/MIME: confiar y desconfiar', () => {
	test('«Confiar» manda la cuenta y la huella, y vuelve a leer la lista', async () => {
		contestar(LIST, [NO_CONFIADA]);
		contestar(TRUST, undefined);
		const vista = tarjeta();
		await asentar();
		const antes = llamadas(LIST).length;

		// Tras confiar, el almacén devuelve el ancla ya confiada.
		contestar(LIST, [{ ...NO_CONFIADA, trusted: true }]);
		await filaBoton(vista, 'Raíz Dos', es['anclas.confiar']).trigger('click');
		await asentar();

		expect(llamadas(TRUST)).toHaveLength(1);
		expect(llamadas(TRUST)[0].args).toEqual({ accountId: 'a1', fingerprint: 'bb22' });
		expect(llamadas(LIST).length).toBe(antes + 1);
		// Y la fila pasó a ofrecer «Desconfiar».
		expect(filaBoton(vista, 'Raíz Dos', es['anclas.desconfiar'])).toBeDefined();
	});

	test('«Desconfiar» manda la cuenta y la huella, y vuelve a leer la lista', async () => {
		contestar(LIST, [CONFIADA]);
		const vista = tarjeta();
		await asentar();
		const antes = llamadas(LIST).length;

		contestar(LIST, [{ ...CONFIADA, trusted: false }]);
		await filaBoton(vista, 'Raíz Uno', es['anclas.desconfiar']).trigger('click');
		await asentar();

		expect(llamadas(DISTRUST)).toHaveLength(1);
		expect(llamadas(DISTRUST)[0].args).toEqual({ accountId: 'a1', fingerprint: 'aa11' });
		expect(llamadas(TRUST)).toHaveLength(0);
		expect(llamadas(LIST).length).toBe(antes + 1);
		expect(filaBoton(vista, 'Raíz Uno', es['anclas.confiar'])).toBeDefined();
	});

	test('una ancla propia también se puede desconfiar', async () => {
		contestar(LIST, [PROPIA]);
		const vista = tarjeta();
		await asentar();

		await filaBoton(vista, 'CN=Mi organización', es['anclas.desconfiar']).trigger('click');
		await asentar();

		expect(llamadas(DISTRUST)[0].args).toEqual({ accountId: 'a1', fingerprint: 'cc33' });
	});

	test('un error distinto del permiso se muestra, sin el botón de pedir permiso', async () => {
		contestar(LIST, [NO_CONFIADA]);
		fallar(TRUST, 'certificado inválido');
		const vista = tarjeta();
		await asentar();

		await filaBoton(vista, 'Raíz Dos', es['anclas.confiar']).trigger('click');
		await asentar();

		expect(vista.text()).toContain('certificado inválido');
		expect(vista.text()).not.toContain(es['anclas.sinPermiso']);
		expect(hayBoton(vista, es['permiso.pedir'])).toBe(false);
	});
});

describe('las anclas S/MIME: importar la raíz propia', () => {
	test('el diálogo sólo ofrece certificados y no elige más de uno', async () => {
		contestar(LIST, []);
		const vista = tarjeta();
		await asentar();

		contestar(DIALOG, null);
		await boton(vista, es['anclas.importar']).trigger('click');
		await asentar();

		const opciones = invocaciones.find((i) => i.comando === DIALOG)?.args as {
			options: { filters: { extensions: string[] }[]; multiple: boolean };
		};
		expect(opciones.options.filters[0].extensions).toEqual(['pem', 'crt', 'cer', 'der']);
		expect(opciones.options.multiple).toBe(false);
		// Sin archivo elegido no se importa nada.
		expect(llamadas(IMPORT)).toHaveLength(0);
	});

	test('con un archivo elegido manda la cuenta y la ruta, y vuelve a leer la lista', async () => {
		contestar(LIST, []);
		const vista = tarjeta();
		await asentar();
		const antes = llamadas(LIST).length;

		contestar(DIALOG, RUTA);
		contestar(LIST, [PROPIA]);
		await boton(vista, es['anclas.importar']).trigger('click');
		await asentar();

		expect(llamadas(IMPORT)).toHaveLength(1);
		expect(llamadas(IMPORT)[0].args).toEqual({ accountId: 'a1', ruta: RUTA });
		expect(llamadas(LIST).length).toBe(antes + 1);
		expect(fila(vista, 'CN=Mi organización').text()).toContain(es['anclas.propia']);
	});

	test('si el almacén rechaza el certificado se muestra el error', async () => {
		contestar(LIST, []);
		contestar(DIALOG, RUTA);
		fallar(IMPORT, 'no es un certificado X.509');
		const vista = tarjeta();
		await asentar();

		await boton(vista, es['anclas.importar']).trigger('click');
		await asentar();

		expect(vista.text()).toContain('no es un certificado X.509');
	});
});

describe('las anclas S/MIME: sin permiso del almacén', () => {
	test('un «no» recordado avisa y ofrece volver a pedir el permiso', async () => {
		contestar(LIST, [NO_CONFIADA]);
		fallar(TRUST, 'store-permission-denied');
		const vista = tarjeta();
		await asentar();

		await filaBoton(vista, 'Raíz Dos', es['anclas.confiar']).trigger('click');
		await asentar();

		expect(vista.text()).toContain(es['anclas.sinPermiso']);
		expect(hayBoton(vista, es['permiso.pedir'])).toBe(true);
		// La marca cruda no se muestra como si fuera un error.
		expect(vista.text()).not.toContain('store-permission-denied');
	});

	test('también al desconfiar y al importar', async () => {
		contestar(LIST, [CONFIADA]);
		fallar(DISTRUST, 'store-permission-denied');
		fallar(IMPORT, 'store-permission-denied');
		contestar(DIALOG, RUTA);
		const vista = tarjeta();
		await asentar();

		await filaBoton(vista, 'Raíz Uno', es['anclas.desconfiar']).trigger('click');
		await asentar();
		expect(vista.text()).toContain(es['anclas.sinPermiso']);

		await boton(vista, es['anclas.importar']).trigger('click');
		await asentar();
		expect(vista.text()).toContain(es['anclas.sinPermiso']);
		expect(llamadas(IMPORT)).toHaveLength(1);
	});

	test('«Pedir permiso de nuevo» invoca el re-pedido y, si se reabre, limpia el aviso', async () => {
		contestar(LIST, [NO_CONFIADA]);
		fallar(TRUST, 'store-permission-denied');
		const vista = tarjeta();
		await asentar();
		await filaBoton(vista, 'Raíz Dos', es['anclas.confiar']).trigger('click');
		await asentar();

		contestar(REASK, { outcome: 'reopened' });
		await boton(vista, es['permiso.pedir']).trigger('click');
		await asentar();

		expect(llamadas(REASK)).toHaveLength(1);
		expect(vista.text()).not.toContain(es['anclas.sinPermiso']);
		expect(hayBoton(vista, es['permiso.pedir'])).toBe(false);
	});

	test('si no se pudo reabrir el diálogo, el aviso sigue y se explica por qué', async () => {
		contestar(LIST, [NO_CONFIADA]);
		fallar(TRUST, 'store-permission-denied');
		const vista = tarjeta();
		await asentar();
		await filaBoton(vista, 'Raíz Dos', es['anclas.confiar']).trigger('click');
		await asentar();

		contestar(REASK, { outcome: 'too_soon' });
		await boton(vista, es['permiso.pedir']).trigger('click');
		await asentar();

		expect(llamadas(REASK)).toHaveLength(1);
		expect(vista.text()).toContain(es['anclas.sinPermiso']);
		expect(vista.text()).toContain(es['permiso.limite']);
	});
});
