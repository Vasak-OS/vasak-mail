import { afterEach, describe, expect, setDefaultTimeout, test } from 'bun:test';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { defineComponent, nextTick, ref } from 'vue';
import { type AnchorView, useAnclas } from '@/composables/use-anclas';
import { contestar, fallar, invocaciones, olvidarFallo, olvidarTodo } from './dobles';

setDefaultTimeout(60_000);

const LIST = 'listar_anclas_smime';
const REASK = 'request_mail_access_again';

const ancla = (fingerprint: string): AnchorView => ({
	fingerprint,
	owner: 'CA',
	display_name: `Raíz ${fingerprint}`,
	not_after: '2099-01-01T00:00:00Z',
	trusted: true,
	from_catalog: true,
});

const VIEJA = [ancla('vieja')];
const NUEVA = [ancla('nueva')];

const vistas: VueWrapper[] = [];

/** Monta el composable dentro de un componente mínimo y devuelve lo que expone. */
function montar(cuenta = ref('a1')) {
	let api!: ReturnType<typeof useAnclas>;
	const vista = mount(
		defineComponent({
			setup() {
				api = useAnclas(() => cuenta.value);
				return () => null;
			},
		}),
	);
	vistas.push(vista);
	return { api, cuenta };
}

async function asentar() {
	for (let i = 0; i < 6; i++) await flushPromises();
}

afterEach(() => {
	for (const v of vistas) v.unmount();
	vistas.length = 0;
	olvidarTodo();
	contestar(LIST, undefined);
	contestar(REASK, undefined);
});

describe('use-anclas: lecturas fuera de orden', () => {
	test('una respuesta vieja que llega tarde no pisa a la más nueva', async () => {
		// Dos lecturas en vuelo: la primera (vieja) resuelve última.
		const resolvers: ((v: AnchorView[]) => void)[] = [];
		contestar(LIST, () => new Promise<AnchorView[]>((resolve) => resolvers.push(resolve)));

		const { api } = montar(); // lectura 1, al montar
		api.retry(); // lectura 2
		await asentar();
		expect(resolvers).toHaveLength(2);

		resolvers[1](NUEVA); // la nueva llega primero
		await asentar();
		resolvers[0](VIEJA); // la vieja llega tarde
		await asentar();

		expect(api.anchors.value.map((a) => a.fingerprint)).toEqual(['nueva']);
	});

	test('un fallo viejo que llega tarde no pisa una lectura nueva con un error', async () => {
		const rechazos: ((e: unknown) => void)[] = [];
		const resolvers: ((v: AnchorView[]) => void)[] = [];
		let n = 0;
		contestar(LIST, () => {
			const i = n++;
			return new Promise<AnchorView[]>((resolve, reject) => {
				if (i === 0) rechazos.push(reject);
				else resolvers.push(resolve);
			});
		});

		const { api } = montar();
		api.retry();
		await asentar();

		resolvers[0](NUEVA);
		await asentar();
		rechazos[0]('lectura vieja rota');
		await asentar();

		expect(api.error.value).toBe('');
		expect(api.anchors.value).toHaveLength(1);
		expect(api.loaded.value).toBe(true);
	});
});

describe('use-anclas: una lectura que falla', () => {
	test('tras una lectura buena, una relectura que falla conserva la lista y deja el error', async () => {
		contestar(LIST, NUEVA);
		const { api } = montar();
		await asentar();
		expect(api.loaded.value).toBe(true);

		fallar(LIST, 'el almacén no está');
		await api.retry();

		expect(api.anchors.value.map((a) => a.fingerprint)).toEqual(['nueva']);
		expect(api.error.value).toContain('el almacén no está');
		expect(api.loaded.value).toBe(true);
	});

	test('en la primera lectura que falla la lista queda vacía y no está cargada', async () => {
		fallar(LIST, 'el almacén no está');
		const { api } = montar();
		await asentar();

		expect(api.anchors.value).toEqual([]);
		expect(api.loaded.value).toBe(false);
		expect(api.error.value).toContain('el almacén no está');
	});

	test('reintentar tras el fallo relee y carga la lista', async () => {
		fallar(LIST, 'el almacén no está');
		const { api } = montar();
		await asentar();

		olvidarFallo(LIST);
		contestar(LIST, NUEVA);
		await api.retry();

		expect(api.error.value).toBe('');
		expect(api.loaded.value).toBe(true);
		expect(api.anchors.value).toHaveLength(1);
	});
});

describe('use-anclas: cambio de cuenta', () => {
	test('al cambiar de cuenta se descarta lo leído y se relee la nueva', async () => {
		contestar(LIST, NUEVA);
		const { api, cuenta } = montar();
		await asentar();
		expect(api.loaded.value).toBe(true);

		// La segunda cuenta tarda: mientras, su lista es desconocida, no la anterior.
		let resolver!: (v: AnchorView[]) => void;
		contestar(LIST, () => new Promise<AnchorView[]>((r) => (resolver = r)));
		cuenta.value = 'a2';
		await nextTick();

		expect(api.loaded.value).toBe(false);
		expect(api.anchors.value).toEqual([]);

		resolver(VIEJA);
		await asentar();
		expect(api.loaded.value).toBe(true);
		expect(api.anchors.value.map((a) => a.fingerprint)).toEqual(['vieja']);
		expect(invocaciones.filter((i) => i.comando === LIST).at(-1)?.args).toEqual({ accountId: 'a2' });
	});

	test('la respuesta de la cuenta anterior que llega tarde no pisa a la nueva', async () => {
		const resolvers: ((v: AnchorView[]) => void)[] = [];
		contestar(LIST, () => new Promise<AnchorView[]>((r) => resolvers.push(r)));
		const { api, cuenta } = montar(); // lectura de a1 en vuelo
		await asentar();
		cuenta.value = 'a2'; // lectura de a2
		await asentar();
		expect(resolvers).toHaveLength(2);

		resolvers[1](NUEVA);
		await asentar();
		resolvers[0](VIEJA);
		await asentar();

		expect(api.anchors.value.map((a) => a.fingerprint)).toEqual(['nueva']);
	});
});

describe('use-anclas: volver a pedir el permiso', () => {
	test('si el invoke rechaza, avisa y conserva el estado «sin permiso»', async () => {
		contestar(LIST, []);
		const { api } = montar();
		await asentar();
		api.permissionDenied.value = true;

		fallar(REASK, 'fallo de IPC');
		await api.reaskPermission();

		expect(api.noticeKey.value).toBe('permiso.error');
		expect(api.permissionDenied.value).toBe(true);
	});

	test('si se reabre el diálogo, limpia el estado «sin permiso»', async () => {
		contestar(LIST, []);
		const { api } = montar();
		await asentar();
		api.permissionDenied.value = true;

		contestar(REASK, { outcome: 'reopened' });
		await api.reaskPermission();

		expect(api.permissionDenied.value).toBe(false);
		expect(api.noticeKey.value).toBe('');
	});
});
