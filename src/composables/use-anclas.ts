import { invoke } from '@tauri-apps/api/core';
import { onMounted, ref, watch } from 'vue';
import {
	isStorePermissionDenied,
	type ReaskOutcome,
	reaskNoticeKey,
	reaskReopened,
} from '@/tools/store-permission';

/**
 * Una ancla de confianza S/MIME tal como la arma el lado Rust
 * (`anclas::AnchorView`): la lista curada reconciliada con lo que la cuenta tiene
 * confiado. Los nombres de los campos son los de Rust.
 */
export interface AnchorView {
	fingerprint: string;
	owner: string;
	display_name: string;
	not_after: string;
	trusted: boolean;
	/** `true` si viene de la lista curada; `false` si la importó la persona. */
	from_catalog: boolean;
}

/**
 * Las anclas de confianza S/MIME de **una** cuenta y las operaciones sobre ellas.
 *
 * Confiar y desconfiar cambian qué firmas se creen válidas, así que el almacén
 * pide el permiso del correo (`store.email`): un «no» recordado llega como la
 * marca [`isStorePermissionDenied`] y se pinta el estado «sin permiso» con el
 * botón de volver a pedirlo, igual que en la lista de mensajes. Listar es sólo
 * lectura de estado público y no abre ningún diálogo.
 */
export function useAnclas(accountId: () => string) {
	const anchors = ref<AnchorView[]>([]);
	const busy = ref(false);
	const error = ref('');
	/** `true` recién cuando una lectura terminó bien: separa «vacía» de «no se
	 * pudo leer», para que la tarjeta no muestre el estado vacío sobre un error. */
	const loaded = ref(false);
	/** La cuenta negó el almacén al confiar/desconfiar: se ofrece re-pedir. */
	const permissionDenied = ref(false);
	/** La clave de texto del aviso tras volver a pedir, si no se reabrió. */
	const noticeKey = ref('');

	/** Secuencia de lecturas: una respuesta vieja no pisa a una más nueva. */
	let refreshSeq = 0;

	async function refresh() {
		const seq = ++refreshSeq;
		const cuenta = accountId();
		error.value = '';
		try {
			const lista = await invoke<AnchorView[]>('listar_anclas_smime', {
				accountId: cuenta,
			});
			// Una lectura disparada antes de un import o de un cambio de cuenta puede
			// resolver última: si ya hay una más nueva en curso, se descarta esta.
			if (seq !== refreshSeq) return;
			// Siempre una lista: una respuesta que no es un arreglo (el almacén sin
			// anclas, o algo raro) no debe dejar `anchors` sin `.length`.
			anchors.value = Array.isArray(lista) ? lista : [];
			loaded.value = true;
		} catch (e) {
			if (seq !== refreshSeq) return;
			// Listar no abre diálogo; un error acá es que el almacén no está. No se
			// vacía la lista: se conserva lo último leído y queda `error` para que la
			// tarjeta ofrezca reintentar la lectura sin repetir ninguna mutación.
			error.value = String(e);
		}
	}

	/** Corre un comando que muta y vuelve a leer. Separa el «no» del almacén. */
	async function run(command: string, args: Record<string, string>) {
		if (busy.value) return;
		busy.value = true;
		error.value = '';
		permissionDenied.value = false;
		noticeKey.value = '';
		try {
			await invoke(command, { accountId: accountId(), ...args });
			await refresh();
		} catch (e) {
			if (isStorePermissionDenied(e)) permissionDenied.value = true;
			else error.value = String(e);
		} finally {
			busy.value = false;
		}
	}

	const trust = (fingerprint: string) => run('confiar_ancla_smime', { fingerprint });
	const distrust = (fingerprint: string) => run('desconfiar_ancla_smime', { fingerprint });
	const importFile = (ruta: string) => run('importar_ancla_smime', { ruta });

	/**
	 * Vuelve a pedir el permiso del almacén. Si se reabre el diálogo, se limpia
	 * el estado «sin permiso» para que la persona reintente la acción (que al
	 * volver a tocar el almacén abre el diálogo); si no, se muestra el aviso.
	 */
	async function reaskPermission() {
		noticeKey.value = '';
		let outcome: ReaskOutcome;
		try {
			outcome = await invoke<ReaskOutcome>('request_mail_access_again');
		} catch {
			// El comando contesta un desenlace aun si el bus falló; que el propio
			// `invoke` rechace es un fallo de IPC. Se avisa y se conserva el estado
			// «sin permiso» para que se pueda reintentar.
			noticeKey.value = 'permiso.error';
			return;
		}
		if (reaskReopened(outcome)) {
			permissionDenied.value = false;
		} else {
			noticeKey.value = reaskNoticeKey(outcome);
		}
	}

	onMounted(refresh);
	watch(accountId, () => {
		// Otra cuenta: su lista es desconocida hasta releerla, no vacía.
		loaded.value = false;
		anchors.value = [];
		error.value = '';
		permissionDenied.value = false;
		noticeKey.value = '';
		void refresh();
	});

	return {
		anchors,
		busy,
		error,
		loaded,
		permissionDenied,
		noticeKey,
		trust,
		distrust,
		importFile,
		reaskPermission,
		retry: refresh,
	};
}
