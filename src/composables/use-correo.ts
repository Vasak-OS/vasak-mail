import { invoke } from '@tauri-apps/api/core';
import {
	type AccountSyncStatus,
	requestSync,
	type SyncRequestFailure,
	syncStatus,
} from '@vasakgroup/plugin-vsk-store';
import { computed, ref } from 'vue';
import { usePreferencias } from '@/composables/use-preferencias';
import type { AuthResults } from '@/tools/autenticacion';
import { claveDe, combinados, esElMismo, TODAS } from '@/tools/bandeja';
import { alcance, filtrados } from '@/tools/busqueda';
import { noAntesDe, quedan } from '@/tools/deshacer';
import type { Saneado } from '@/tools/formato';
import type { PgpStatus } from '@/tools/pgp';
import { enSegundos } from '@/tools/programar';
import type { SmimeStatus } from '@/tools/smime';
import {
	isStorePermissionDenied,
	type ReaskOutcome,
	reaskNoticeKey,
	reaskReopened,
} from '@/tools/store-permission';

/**
 * La carpeta de entrada, que es la única que tienen todas las cuentas con el
 * mismo nombre.
 *
 * Es lo que se muestra en la bandeja combinada: las demás carpetas son de cada
 * cuenta, y «Enviados» de una no es «Enviados» de la otra — puede ni existir.
 */
const ENTRADA = 'INBOX';

/** Una cuenta con correo. */
export interface Cuenta {
	account_id: string;
	display_name: string;
	sin_leer: number;
	/** Vacío si la cuenta anda. Si no, qué pasó. */
	error: string;
}

/** Una carpeta del servidor. */
export interface Casilla {
	/** El nombre que se le manda al servidor. */
	ruta: string;
	/** El nombre que se muestra, ya decodificado. */
	nombre: string;
	/** `entrada`, `enviados`, `papelera`, `spam`, `borradores`, `archivo`,
	 *  `todo` o `ninguno`. Lo calcula el sincronizador, que es quien habla IMAP. */
	uso: string;
	/** Si se puede abrir. Las que no, existen sólo como rama de la jerarquía. */
	seleccionable: boolean;
}

/**
 * Un mensaje en la lista, sin su cuerpo.
 *
 * `account_id` y `casilla` **no vienen del servicio**: se los pone esta ventana
 * al traerlos, porque es la que sabe a quién se los pidió. Van pegados a cada
 * mensaje y no leídos de la cuenta elegida en el momento de usarlos, que es lo
 * que hace que abrir, marcar y responder no puedan equivocarse de cuenta cuando
 * la lista es la combinada — o cuando alguien cambia de carpeta mientras un
 * pedido viaja. Ver `tools/bandeja.ts`.
 */
export interface Resumen {
	account_id: string;
	casilla: string;
	uid: number;
	/** Cómo se firma quien lo mandó. */
	de: string;
	/** Su dirección de verdad. Se muestra **junto al nombre**, no en su lugar. */
	direccion: string;
	asunto: string;
	/** ISO 8601, o vacío si la fecha del mensaje no se entendió. */
	fecha: string;
	sin_leer: boolean;
	con_adjuntos: boolean;
	/**
	 * El número del mensaje en el almacén del sistema, si la lista salió de
	 * ahí. Con él, abrirlo no va al servidor. `null` si vino en vivo.
	 */
	store_id?: number | null;
}

/**
 * Un archivo pegado a un mensaje.
 *
 * El nombre viene **ya saneado** del sincronizador: sin separadores de ruta,
 * sin `..` y sin caracteres de control. Lo eligió quien mandó el mensaje, así
 * que se propone y no se obedece.
 */
export interface Adjunto {
	/** El número de parte en el árbol MIME, para pedirla al servidor. */
	parte: string;
	nombre: string;
	tipo: string;
}

/** Un mensaje abierto. */
export interface Abierto {
	texto: string;
	recortado: boolean;
	adjuntos: Adjunto[];
	/**
	 * El mismo mensaje con su formato, ya saneado, o `null` si no traía HTML.
	 *
	 * Viene **además** del texto y no en su lugar: el texto plano se queda como
	 * la vista segura de siempre y la ventana elige cuál muestra. Lo que hay acá
	 * ya pasó por el saneador del servicio —sin `<script>`, sin `on*`, sin
	 * `<iframe>` y sin ninguna imagen cargándose sola— y aun así se dibuja
	 * aislado. Ver `tools/formato.ts`.
	 */
	con_formato: Saneado | null;
	/** El identificador del original, para enganchar la respuesta al hilo. */
	message_id: string;
	referencias: string[];
	/** A dónde va la respuesta: el `Reply-To` si lo hay, el remitente si no. */
	responder_a: string;
	nombre: string;
	/**
	 * Si venía firmado o cifrado, o `null`/ausente si no. Sólo lo trae el almacén:
	 * la lectura en vivo no verifica ni descifra. Ver `tools/smime.ts`.
	 */
	smime?: SmimeStatus | null;
	/** Lo mismo para OpenPGP. Ver `tools/pgp.ts`. */
	pgp?: PgpStatus | null;
	/**
	 * La autenticación del remitente (SPF/DKIM/DMARC) que informó el servidor.
	 * `null`/ausente si no había cabecera de confianza. Sólo del almacén. Ver
	 * `tools/autenticacion.ts`.
	 */
	authentication?: AuthResults | null;
	/**
	 * El `authserv-id` de **confianza** de la cuenta (`GetTrustedAuthservId`): con
	 * qué nombre se identifica su servidor de entrada. Vacío/ausente si la cuenta
	 * no lo tiene configurado —y entonces no hay distintivo «autenticado»
	 * (fail-safe)—. Se compara con `authentication.authserv_id`. Ver
	 * `tools/autenticacion.ts`.
	 */
	trusted_authserv_id?: string;
}

/** Un archivo para pegar a un mensaje, ya leído. */
export interface AdjuntoParaMandar {
	nombre: string;
	tipo: string;
	/** El contenido en base64. */
	contenido: string;
	/** Cuánto pesa el archivo de verdad, para poder decirlo. */
	bytes: number;
}

/** Lo que se escribe. **Sin el remitente**: lo pone el servicio. */
export interface Borrador {
	para: string[];
	cc: string[];
	asunto: string;
	cuerpo: string;
	en_respuesta_a: string;
	referencias: string[];
	/** Los archivos que van pegados, con su contenido. */
	adjuntos?: AdjuntoParaMandar[];
	/**
	 * Firmar con S/MIME al salir. Se llama `firmar` porque es el nombre que
	 * espera el servicio en el cable. Ausente o `false`: no se firma.
	 */
	firmar?: boolean;
	/** Método de firma explícito (`metodo_firma` en el cable). Ausente: lo decide `firmar`. */
	metodo_firma?: 'none' | 'smime' | 'pgp';
	/** Método de cifrado (`metodo_cifrado` en el cable). Ausente: sin cifrar. */
	metodo_cifrado?: 'pgp';
	/**
	 * Cuándo recordar este mensaje si nadie responde, en epoch **segundos**.
	 * Ausente: sin seguimiento. Se llama `recordar_en` como en el cable.
	 */
	recordar_en?: number;
}

/** Un mensaje pospuesto, como lo publica `list_snoozed`. */
export interface Pospuesto {
	message_id: string;
	casilla_origen: string;
	uid?: number | null;
	uidvalidity?: number | null;
	/** Cuándo vuelve a la vista, en epoch segundos. */
	volver_a: number;
}

/**
 * Un pospuesto con la cuenta a la que pertenece y, si se pospuso en esta
 * sesión, de qué trataba. El servicio no guarda el asunto: sin esto la lista
 * mostraría sólo el identificador.
 */
export interface PospuestoVisible extends Pospuesto {
	account_id: string;
	asunto?: string;
	de?: string;
}

/** Un mensaje esperando salir. */
export interface Saliente {
	id: string;
	account_id: string;
	borrador: Borrador;
	intentos: number;
	/** `pendiente` o `trabado`. */
	estado: string;
	ultimo_error: string;
	/** Si está esperando la hora que se le pidió, en vez de estar saliendo. */
	esperando_su_hora: boolean;
}

/**
 * El correo que hay y el que se está leyendo.
 *
 * ── Nada de esto habla IMAP ─────────────────────────────────────────────────
 *
 * Todo sale de `vasak-accounts-sync`, que ya tiene la conexión abierta. Esta
 * ventana no ve una contraseña ni abre una conexión propia; ver `correo.rs`.
 */
export function useCorreo() {
	const { segundosParaDeshacer } = usePreferencias();
	const cuentas = ref<Cuenta[]>([]);
	/**
	 * Qué se está mirando: una cuenta, o [`TODAS`] si es la bandeja combinada.
	 *
	 * Vacío quiere decir otra cosa —que no hay ninguna cuenta conectada— y por eso
	 * «todas» tiene su propio valor y no reusa el vacío.
	 */
	const elegida = ref('');
	const casillas = ref<Casilla[]>([]);
	/**
	 * La carpeta abierta, como ruta.
	 *
	 * Arranca en `INBOX` y no vacía: es la que el sincronizador mantiene al día
	 * con IDLE, o sea la única que aparece al instante. Las demás se traen del
	 * servidor cuando alguien las abre.
	 */
	const casilla = ref(ENTRADA);

	/** Lo que se escribió en el buscador. */
	const consulta = ref('');
	/**
	 * Lo que contestó el servidor, o `null` si todavía no se le preguntó.
	 *
	 * Aparte de `mensajes` a propósito: son dos respuestas distintas a la misma
	 * pregunta —«los últimos doscientos que coinciden» y «todo lo que el servidor
	 * encontró»— y mezclarlas haría imposible decir cuál se está mostrando.
	 */
	const delServidor = ref<Resumen[] | null>(null);
	const buscandoEnElServidor = ref(false);

	/** Si lo que se está mirando es la bandeja combinada. */
	const combinada = computed(() => elegida.value === TODAS);

	/**
	 * Cuánto correo sin leer hay en total.
	 *
	 * Se suma acá y no lo manda el servicio: la cuenta que falló trae cero, y
	 * sumarlo igual es correcto — no es que no tenga correo, es que no se sabe, y
	 * eso ya lo dice su propio aviso de error.
	 */
	const sinLeerEnTotal = computed(() => cuentas.value.reduce((total, c) => total + c.sin_leer, 0));
	const mensajes = ref<Resumen[]>([]);
	const abierto = ref<Resumen | null>(null);
	const cuerpo = ref<Abierto | null>(null);

	const salientes = ref<Saliente[]>([]);
	const enviando = ref(false);
	/** Si en vez de una carpeta se está viendo la lista de pospuestos. */
	const viendoPospuestos = ref(false);
	const pospuestos = ref<PospuestoVisible[]>([]);
	const cargandoPospuestos = ref(false);
	/**
	 * Lo último que se pospuso, mientras se pueda deshacer. `messageId` es
	 * `null` si el servicio no lo listó: se avisa igual, pero sin deshacer.
	 */
	const pospuestoReciente = ref<{
		accountId: string;
		messageId: string | null;
		volverA: Date;
	} | null>(null);
	/** De qué trataba cada pospuesto de esta sesión, por identificador. */
	const detalleDePospuestos = new Map<string, { asunto: string; de: string }>();
	const cargandoLista = ref(false);
	const cargandoMensaje = ref(false);
	/** Lo que impidió leer algo, en el idioma de lo que la persona puede hacer. */
	const error = ref('');
	/**
	 * Si la persona le dijo que no al almacén del correo. La lista queda en el
	 * estado de «sin permiso», con el botón para volver a pedirlo
	 * (`tools/store-permission.ts`), en vez de un error encima del correo.
	 */
	const sinPermiso = ref(false);

	/**
	 * Cuál es la carga vigente, para la lista y para el mensaje por separado.
	 *
	 * Sin esto, hacer clic en tres mensajes seguidos deja tres pedidos en el aire
	 * y gana el que conteste último: el panel termina mostrando el cuerpo de un
	 * mensaje con el encabezado de otro, que es la peor forma posible de
	 * equivocarse en un cliente de correo.
	 */
	let listaVigente = 0;
	let mensajeVigente = 0;
	/** Los «marcar como leído» que todavía están viajando. */
	const marcando = new Set<string>();

	/**
	 * Lo que está esperando salir.
	 *
	 * Aparte de las cuentas y sin tirar la lista si falla: la cola es del
	 * servicio y no de una cuenta, y no poder leerla no puede impedir leer el
	 * correo que sí llegó.
	 */
	async function cargarSalida() {
		try {
			salientes.value = await invoke<Saliente[]>('listar_salientes');
		} catch (e) {
			console.error('no se pudo leer la cola de salida', e);
		}
	}

	/** El estado de la sincronización de cada cuenta, del almacén. */
	const syncStatuses = ref<AccountSyncStatus[]>([]);
	/** Las cuentas a las que el último «Actualizar» no les pudo pedir una vuelta. */
	const refreshFailures = ref<SyncRequestFailure[]>([]);

	/**
	 * Lee el estado de la sincronización. Si no se puede, se deja el que había:
	 * no saber el estado no es un error que haya que mostrar encima del correo.
	 */
	async function loadSyncStatus() {
		try {
			syncStatuses.value = await syncStatus('email');
		} catch (e) {
			console.error('no se pudo leer el estado de la sincronización', e);
		}
	}

	/**
	 * Cuando cambia el estado: se relee, y un «se pidió hace un momento» deja de
	 * valer en cuanto hay una vuelta en marcha.
	 */
	async function onSyncStatusChanged() {
		refreshFailures.value = refreshFailures.value.filter((f) => f.reason !== 'too_soon');
		await loadSyncStatus();
	}

	/**
	 * El botón «Actualizar».
	 *
	 * Lo que se ve sale del almacén del sistema, que el sincronizador mantiene
	 * al día solo; esto le pide que traiga ya lo nuevo de las cuentas a la
	 * vista, y relee lo que hay mientras tanto. Lo que llegue después se avisa
	 * con `correo-cambio`, como cualquier novedad.
	 */
	async function refresh() {
		const ids = combinada.value
			? cuentas.value.map((c) => c.account_id)
			: elegida.value
				? [elegida.value]
				: [];
		try {
			refreshFailures.value = await requestSync(ids);
		} catch (e) {
			console.error('no se pudo pedir una vuelta al sincronizador', e);
			refreshFailures.value = ids.map((account_id) => ({
				account_id,
				reason: 'unavailable' as const,
			}));
		}
		await Promise.all([loadSyncStatus(), reload()]);
	}

	/**
	 * Relee lo que hay —cuentas, mensajes y carpetas— sin pedirle nada al
	 * sincronizador. Es lo que se hace cuando avisa que cambió algo: una
	 * vuelta puede sumar o sacar carpetas, y sin releerlas la lista de al
	 * costado se queda con las de antes.
	 */
	async function reload() {
		await cargarCuentas();
		await cargarCasillas();
		if (viendoPospuestos.value) {
			await cargarPospuestos();
		}
	}

	/**
	 * Vuelve a pedir el permiso del almacén y, si se pudo pedir y reabrió el
	 * diálogo, relee: al releer aparece el diálogo de `vasak-permissions`. Si la
	 * persona vuelve a decir que no, la lista sigue en el estado de «sin
	 * permiso». Devuelve la clave de traducción del aviso cuando no se pudo **ni
	 * reabrir** —el techo de uno por minuto, o un recurso ajeno—, para que la
	 * vista la muestre; cadena vacía cuando sí se reabrió y ya se releyó.
	 */
	async function pedirPermisoDeNuevo(): Promise<string> {
		let outcome: ReaskOutcome;
		try {
			outcome = await invoke<ReaskOutcome>('request_mail_access_again');
		} catch {
			// El comando contesta un desenlace aun si el bus falló; que el propio
			// `invoke` rechace es un fallo de IPC, y se dice como tal.
			return 'permiso.error';
		}
		if (reaskReopened(outcome)) {
			await reload();
			return '';
		}
		return reaskNoticeKey(outcome);
	}

	async function cargarCuentas() {
		await cargarSalida();
		try {
			const nuevas = await invoke<Cuenta[]>('listar_cuentas');
			cuentas.value = nuevas;
			error.value = '';

			// Qué mostrar si lo que estaba elegido ya no vale.
			//
			// **Con más de una cuenta, la combinada**: es lo que la gente espera
			// de un cliente de correo con varias casillas, y elegir una por ella
			// esconde el correo de las otras sin decirlo. Con una sola, esa
			// cuenta, porque «todas» de una sola es lo mismo con un clic de más.
			const sigueValiendo =
				(elegida.value === TODAS && nuevas.length > 1) ||
				nuevas.some((c) => c.account_id === elegida.value);

			if (!sigueValiendo) {
				if (nuevas.length > 1) {
					await elegir(TODAS);
				} else if (nuevas.length === 1) {
					await elegir(nuevas[0].account_id);
				} else {
					elegida.value = '';
					mensajes.value = [];
					casillas.value = [];
					cerrar();
				}
			} else {
				await cargarMensajes();
			}
		} catch (e) {
			// Que no esté el sincronizador no es un fallo de esta ventana:
			// simplemente no hay correo que mostrar todavía.
			cuentas.value = [];
			mensajes.value = [];
			cerrar();
			error.value = String(e);
		}
	}

	/**
	 * Los mensajes de una cuenta y una carpeta, con de dónde salieron pegados.
	 *
	 * El sello va acá, en el único lugar que sabe a quién se los pidió. De ahí en
	 * adelante nada vuelve a mirar la cuenta elegida para saber de quién es un
	 * mensaje.
	 */
	async function traerDe(accountId: string, ruta: string): Promise<Resumen[]> {
		const lista = await invoke<Resumen[]>('listar_mensajes', {
			accountId,
			casilla: ruta,
		});
		return lista.map((m) => ({ ...m, account_id: accountId, casilla: ruta }));
	}

	async function cargarMensajes() {
		if (!elegida.value) {
			mensajes.value = [];
			return;
		}

		const mio = ++listaVigente;
		cargandoLista.value = true;
		const fallos: string[] = [];
		// Si alguna lectura chocó con el «no» al almacén. Se decide al final, para
		// que una relectura con el permiso ya concedido lo apague sola.
		let denegado = false;

		try {
			let lista: Resumen[];

			if (combinada.value) {
				// **Una cuenta que falla no puede vaciar la bandeja de las otras.**
				// Se trae lo que se pueda y se dice lo que no, con el nombre de la
				// cuenta adelante: «no se pudo leer» no le dice a nadie cuál de sus
				// dos casillas está rota.
				//
				// Siempre la de entrada: las carpetas son de cada cuenta y
				// «Enviados» de una no es «Enviados» de la otra.
				const listas = await Promise.all(
					cuentas.value.map(async (c) => {
						try {
							return await traerDe(c.account_id, ENTRADA);
						} catch (e) {
							// El «no» al almacén no es un aviso por cuenta: es el mismo
							// permiso para todas, así que se marca una vez y la vista
							// muestra el estado de «sin permiso» con su botón.
							if (isStorePermissionDenied(e)) {
								denegado = true;
								return [];
							}
							fallos.push(`${c.display_name}: ${e}`);
							return [];
						}
					})
				);
				lista = combinados(listas);
			} else {
				// Por el mismo comparador que la combinada: lo más nuevo arriba.
				// El almacén ya devuelve ordenado (`ORDER BY sort_key DESC`), pero
				// el camino en vivo da el orden crudo de IMAP —por UID ascendente,
				// o sea lo más viejo primero—, así que ordenar acá lo deja parejo
				// venga de donde venga, igual que la bandeja unificada.
				lista = combinados([await traerDe(elegida.value, casilla.value)]);
			}

			if (mio !== listaVigente) {
				return;
			}
			mensajes.value = lista;
			error.value = fallos.join(' · ');

			// Si el que estaba abierto ya no está, se cierra el panel: dejarlo
			// mostraría un mensaje que se borró desde otro dispositivo como si
			// siguiera ahí.
			//
			// **Por la clave entera y no por el `uid`**: en la combinada, el 7 de
			// una cuenta no es el 7 de la otra, y comparar números dejaba abierto
			// un mensaje que ya no estaba porque otra cuenta tenía uno con el
			// mismo número.
			if (abierto.value && !lista.some((m) => esElMismo(m, abierto.value))) {
				cerrar();
			}
		} catch (e) {
			if (mio === listaVigente) {
				// El «no» al almacén no es un error que mostrar encima del correo:
				// es el estado de «sin permiso», que la vista pinta con su botón.
				if (isStorePermissionDenied(e)) {
					denegado = true;
					mensajes.value = [];
				} else {
					error.value = String(e);
				}
			}
		} finally {
			if (mio === listaVigente) {
				sinPermiso.value = denegado;
				cargandoLista.value = false;
			}
		}
	}

	/**
	 * Las carpetas de la cuenta elegida.
	 *
	 * Si falla, la lista queda vacía y el resto sigue andando: sin carpetas se
	 * ve la de entrada, que es lo que se veía antes de que existieran. Un
	 * servidor que no contesta el `LIST` no puede dejar a nadie sin su correo.
	 */
	async function cargarCasillas() {
		// En la combinada no se listan: las carpetas son de cada cuenta y una
		// lista mezclada no se podría abrir.
		if (!elegida.value || combinada.value) {
			casillas.value = [];
			return;
		}
		try {
			casillas.value = await invoke<Casilla[]>('listar_casillas', {
				accountId: elegida.value,
			});
		} catch (e) {
			casillas.value = [];
			console.error('no se pudieron leer las carpetas', e);
		}
	}

	/** Muestra una cuenta, o [`TODAS`] para la bandeja combinada. */
	async function elegir(accountId: string) {
		viendoPospuestos.value = false;
		elegida.value = accountId;
		// Volver a la de entrada al cambiar de cuenta. La carpeta que estaba
		// abierta es de la cuenta anterior: «Enviados» de una no es «Enviados»
		// de la otra, y puede no existir.
		casilla.value = ENTRADA;
		limpiarBusqueda();
		cerrar();
		casillas.value = [];
		await cargarMensajes();
		await cargarCasillas();
	}

	/**
	 * Lo que se ve en la lista: el filtro local, o lo que trajo el servidor.
	 *
	 * Mientras se escribe filtra lo que ya está, que es instantáneo. Al pedir la
	 * búsqueda en el servidor, lo que vuelve reemplaza a la lista — y `alcance`
	 * es lo que permite decir cuál de las dos cosas se está mirando.
	 */
	const visibles = computed(() =>
		delServidor.value !== null ? delServidor.value : filtrados(mensajes.value, consulta.value)
	);

	const queSeVe = computed(() => alcance(consulta.value, delServidor.value !== null));

	/** Escribir vuelve al filtro local: lo del servidor era para otra consulta. */
	function escribirEnElBuscador(texto: string) {
		consulta.value = texto;
		delServidor.value = null;
	}

	function limpiarBusqueda() {
		consulta.value = '';
		delServidor.value = null;
	}

	/**
	 * Le pregunta al servidor, que es el único que tiene el correo entero.
	 *
	 * Se busca en el remitente, el asunto y el cuerpo: son los tres campos por
	 * los que la gente busca, y el del cuerpo es el que el filtro local no puede
	 * hacer nunca — los cuerpos no se guardan en ninguna parte.
	 */
	async function buscarEnElServidor() {
		const texto = consulta.value.trim();
		if (!texto || !elegida.value) {
			return;
		}

		buscandoEnElServidor.value = true;
		error.value = '';
		try {
			const terminos = JSON.stringify([{ campo: 'cualquiera', valor: texto }]);
			delServidor.value = await invoke<Resumen[]>('buscar_mensajes', {
				accountId: elegida.value,
				casilla: casilla.value,
				terminos,
			});
		} catch (e) {
			// Se deja el filtro local a la vista en vez de vaciar la lista: no
			// poder preguntarle al servidor no borra lo que ya se tenía.
			delServidor.value = null;
			error.value = String(e);
		} finally {
			buscandoEnElServidor.value = false;
		}
	}

	/** Abre una carpeta de la cuenta que ya está elegida. */
	async function elegirCasilla(ruta: string) {
		// Volver de «Pospuestos» a la carpeta que ya estaba elegida tiene que
		// releerla: pudo haber vuelto un mensaje mientras tanto.
		const venia = viendoPospuestos.value;
		viendoPospuestos.value = false;
		// En la combinada no hay carpetas que elegir: son de cada cuenta.
		if (combinada.value || (casilla.value === ruta && !venia)) {
			return;
		}
		casilla.value = ruta;
		limpiarBusqueda();
		cerrar();
		await cargarMensajes();
	}

	async function abrir(resumen: Resumen) {
		const mio = ++mensajeVigente;
		abierto.value = resumen;
		cuerpo.value = null;
		cargandoMensaje.value = true;
		error.value = '';

		try {
			// **De dónde salió el mensaje, no de lo que está elegido ahora.** En
			// la combinada eso serían dos cosas distintas, y el panel mostraría el
			// cuerpo de un mensaje con el encabezado de otro.
			const traido = await invoke<Abierto>('open_message', {
				accountId: resumen.account_id,
				casilla: resumen.casilla,
				uid: resumen.uid,
				storeId: resumen.store_id ?? null,
			});
			if (mio !== mensajeVigente) {
				return;
			}
			cuerpo.value = traido;
		} catch (e) {
			if (mio === mensajeVigente) {
				error.value = String(e);
			}
		} finally {
			if (mio === mensajeVigente) {
				cargandoMensaje.value = false;
			}
		}
	}

	function cerrar() {
		mensajeVigente++;
		abierto.value = null;
		cuerpo.value = null;
		cargandoMensaje.value = false;
	}

	/**
	 * Marca como leído, sólo cuando la persona lo pide.
	 *
	 * **No al abrir el mensaje.** El sincronizador trae todo con `BODY.PEEK`, que
	 * mira sin marcar, justamente para que esto sea una decisión: que pasar por
	 * encima de un mensaje con las flechas te vacíe el contador de sin leer es de
	 * los errores más molestos que puede tener un cliente de correo.
	 */
	async function marcarLeido(mensaje: Resumen) {
		// **Todo sale del mensaje y nada de lo que está elegido ahora.** Entre el
		// pedido y su respuesta la persona puede cambiar de cuenta o de carpeta,
		// y leerlo del otro lado del `await` marcaba como leído el mensaje 7 de
		// la que quedó a la vista en vez del de la que se le pidió — y le restaba
		// uno a su contador. En la bandeja combinada eso deja de ser hipotético:
		// los dos «7» están en la misma lista.
		const clave = claveDe(mensaje);

		// Uno por vez y por mensaje. El botón sigue activo mientras el comando
		// viaja, así que dos clics rápidos mandan lo mismo dos veces; el servidor
		// lo aguanta —marcar dos veces lo leído no hace nada— pero acá se restaba
		// uno al contador cada vez, y la cuenta quedaba diciendo menos correo sin
		// leer del que tiene.
		if (marcando.has(clave)) {
			return;
		}
		marcando.add(clave);

		try {
			await invoke('marcar_leido', {
				accountId: mensaje.account_id,
				casilla: mensaje.casilla,
				uid: mensaje.uid,
			});

			// El contador de **esa** cuenta, esté a la vista o no: el mensaje se
			// leyó igual.
			const cuenta = cuentas.value.find((c) => c.account_id === mensaje.account_id);
			if (cuenta && cuenta.sin_leer > 0) {
				cuenta.sin_leer -= 1;
			}

			// Lo que se ve, en cambio, se busca por la clave entera: en la
			// combinada hay varios mensajes con el mismo `uid`, y marcar por
			// número ponía en negrita normal al de otra cuenta.
			const enLaLista = mensajes.value.find((m) => esElMismo(m, mensaje));
			if (enLaLista) {
				enLaLista.sin_leer = false;
			}
			if (esElMismo(abierto.value, mensaje) && abierto.value) {
				abierto.value = { ...abierto.value, sin_leer: false };
			}
		} catch (e) {
			error.value = String(e);
		} finally {
			marcando.delete(clave);
		}
	}

	/**
	 * Saca un mensaje de su carpeta en el servidor: lo archiva —lo mueve a la
	 * carpeta con uso `archivo`— o lo manda a la papelera.
	 *
	 * Como `marcarLeido`, todo sale del mensaje y no de lo elegido ahora, y uno
	 * por vez: dos teclazos rápidos moverían dos veces el mismo `uid`, y el
	 * segundo le caería a lo que el servidor tenga con ese número en la carpeta.
	 *
	 * Devuelve qué pasó para que la ventana lo diga: `done`, `keptOriginal` (la
	 * copia llegó pero el original quedó, en un servidor sin `MOVE` ni
	 * `UIDPLUS`: el mensaje sigue en la carpeta y por eso no se saca de la
	 * lista), `noArchive` (la cuenta no tiene carpeta de archivo), `busy` (ya hay
	 * un pedido en vuelo para ese mensaje: no es un fallo) o `failed` (el motivo
	 * queda en `error`, por ejemplo una cuenta sin papelera).
	 */
	async function removeFromMailbox(
		mensaje: Resumen,
		how: 'archive' | 'delete'
	): Promise<'done' | 'keptOriginal' | 'noArchive' | 'busy' | 'failed'> {
		const clave = claveDe(mensaje);
		if (marcando.has(clave)) {
			return 'busy';
		}
		marcando.add(clave);
		// Lo que quedó a la vista del pedido anterior no es de éste.
		error.value = '';

		try {
			let outcome: string;
			if (how === 'archive') {
				// Las carpetas **de la cuenta del mensaje**: en la combinada las que
				// están a la vista no son de ninguna.
				const deLaCuenta = await invoke<Casilla[]>('listar_casillas', {
					accountId: mensaje.account_id,
				});
				const archivo = deLaCuenta.find((c) => c.uso === 'archivo' && c.seleccionable);
				if (!archivo) {
					return 'noArchive';
				}
				outcome = await invoke<string>('move_message', {
					accountId: mensaje.account_id,
					mailbox: mensaje.casilla,
					uid: mensaje.uid,
					destination: archivo.ruta,
				});
			} else {
				outcome = await invoke<string>('delete_message', {
					accountId: mensaje.account_id,
					mailbox: mensaje.casilla,
					uid: mensaje.uid,
				});
			}

			if (outcome === 'sin_borrar_el_viejo') {
				return 'keptOriginal';
			}
			mensajes.value = mensajes.value.filter((m) => !esElMismo(m, mensaje));
			if (esElMismo(abierto.value, mensaje)) {
				cerrar();
			}
			return 'done';
		} catch (e) {
			error.value = String(e);
			return 'failed';
		} finally {
			marcando.delete(clave);
		}
	}

	/** Las cuentas cuyos pospuestos se piden: la elegida, o todas en la combinada. */
	function cuentasAMirar(): string[] {
		return combinada.value
			? cuentas.value.map((c) => c.account_id)
			: elegida.value
				? [elegida.value]
				: [];
	}

	/** Lee los pospuestos de la cuenta elegida, o de todas en la combinada. */
	async function cargarPospuestos() {
		cargandoPospuestos.value = true;
		try {
			const porCuenta = await Promise.all(
				cuentasAMirar().map(async (accountId) =>
					(await invoke<Pospuesto[]>('list_snoozed', { accountId })).map((p) => ({
						...p,
						account_id: accountId,
						...detalleDePospuestos.get(p.message_id),
					}))
				)
			);
			// Los que vuelven antes, arriba.
			pospuestos.value = porCuenta.flat().sort((a, b) => a.volver_a - b.volver_a);
		} catch (e) {
			error.value = String(e);
		} finally {
			cargandoPospuestos.value = false;
		}
	}

	/** Muestra la lista de pospuestos en lugar de una carpeta. */
	async function verPospuestos() {
		viendoPospuestos.value = true;
		limpiarBusqueda();
		cerrar();
		await cargarPospuestos();
	}

	/**
	 * Pospone un mensaje hasta `volverA`: el servicio lo saca de la vista y lo
	 * devuelve a su carpeta a esa hora. Como `removeFromMailbox`, todo sale del
	 * mensaje y no de lo elegido ahora.
	 *
	 * Devuelve `true` si quedó pospuesto. Para poder deshacer hace falta el
	 * identificador que usa el servicio, que no vuelve del comando: se busca en
	 * la lista de pospuestos por carpeta y número.
	 */
	async function posponer(mensaje: Resumen, volverA: Date): Promise<boolean> {
		const clave = claveDe(mensaje);
		if (marcando.has(clave)) {
			return false;
		}
		marcando.add(clave);
		error.value = '';
		try {
			await invoke('snooze_message', {
				accountId: mensaje.account_id,
				mailbox: mensaje.casilla,
				uid: mensaje.uid,
				returnAt: enSegundos(volverA),
			});
			mensajes.value = mensajes.value.filter((m) => !esElMismo(m, mensaje));
			if (esElMismo(abierto.value, mensaje)) {
				cerrar();
			}

			let messageId: string | null = null;
			try {
				const lista = await invoke<Pospuesto[]>('list_snoozed', {
					accountId: mensaje.account_id,
				});
				messageId =
					lista.find((p) => p.casilla_origen === mensaje.casilla && p.uid === mensaje.uid)
						?.message_id ?? null;
			} catch (e) {
				// Ya está pospuesto: no poder buscar el identificador sólo quita el «Deshacer».
				console.error('no se pudo leer la lista de pospuestos', e);
			}
			if (messageId) {
				detalleDePospuestos.set(messageId, { asunto: mensaje.asunto, de: mensaje.de });
			}
			pospuestoReciente.value = { accountId: mensaje.account_id, messageId, volverA };
			return true;
		} catch (e) {
			error.value = String(e);
			return false;
		} finally {
			marcando.delete(clave);
		}
	}

	/** Cancela un posponer: el mensaje vuelve a su carpeta ya. */
	async function cancelarPosponer(accountId: string, messageId: string): Promise<boolean> {
		try {
			await invoke('cancel_snooze', { accountId, messageId });
			detalleDePospuestos.delete(messageId);
			if (viendoPospuestos.value) {
				await cargarPospuestos();
			} else {
				await cargarMensajes();
			}
			return true;
		} catch (e) {
			error.value = String(e);
			return false;
		}
	}

	/** El «Deshacer» del aviso de posponer. */
	async function deshacerPosponer() {
		const reciente = pospuestoReciente.value;
		pospuestoReciente.value = null;
		if (reciente?.messageId) {
			await cancelarPosponer(reciente.accountId, reciente.messageId);
		}
	}

	/** Deja de ofrecer deshacer, sin tocar nada. */
	function olvidarPosponer() {
		pospuestoReciente.value = null;
	}

	/**
	 * Pone el mensaje en la cola.
	 *
	 * Vuelve `true` si quedó guardado. El envío pasa después: lo que este
	 * `await` espera es que el mensaje esté a salvo en el disco del servicio, no
	 * que el servidor lo haya aceptado. Por eso la ventana se puede cerrar
	 * enseguida sin perder nada.
	 */
	/**
	 * Lo último que se mandó, mientras se pueda deshacer.
	 *
	 * Guarda el borrador y no sólo el identificador: deshacer tiene que
	 * **devolver lo escrito**, no sólo sacarlo de la cola. Sacarlo y perder el
	 * texto no es deshacer, es borrar.
	 */
	const enCamino = ref<{ id: string; borrador: Borrador; hasta: string } | null>(null);

	/**
	 * Encola un mensaje.
	 *
	 * `cuando` vacío quiere decir «con la ventana para arrepentirse»: se encola
	 * pidiendo que no salga antes de dentro de unos segundos. Con una hora, es
	 * un envío programado y **no** se ofrece deshacer — para eso está el botón
	 * de descartar en la cola, que sirve hasta que salga.
	 */
	async function enviar(accountId: string, borrador: Borrador, cuando = ''): Promise<boolean> {
		// **La cuenta viene por argumento y no de `elegida`.** Entre abrir la
		// ventana de redacción y apretar «Enviar» se puede cambiar de casilla, y
		// leer la elegida acá mandaría desde la otra: el mensaje sale con una
		// dirección que no es la que se estaba mirando al escribirlo, y una
		// respuesta se va con la identidad equivocada.
		if (!cuentas.value.some((c) => c.account_id === accountId)) {
			error.value = String(new Error('la cuenta desde la que escribiste ya no está'));
			return false;
		}

		enviando.value = true;
		error.value = '';
		try {
			const programado = cuando !== '';
			// La ventana para arrepentirse sale de las preferencias. Es de este
			// lado y no del servicio: el servicio recibe una hora, y quien la
			// calcula es quien dibuja la cuenta regresiva.
			const hasta = programado ? cuando : noAntesDe(new Date(), segundosParaDeshacer.value);
			const id = await invoke<string>('enviar_mensaje', {
				accountId,
				borrador,
				noAntesDe: hasta,
			});
			// Un programado para el lunes no lleva cuenta regresiva: el cartel
			// se quedaría tres días en pantalla ofreciendo deshacer algo que
			// todavía falta mucho. Se descarta desde la cola, que lo muestra.
			enCamino.value = programado ? null : { id, borrador, hasta };
			await cargarSalida();
			return true;
		} catch (e) {
			// Un borrador que no se puede armar —una dirección mal escrita—
			// vuelve en el acto, que es cuando la persona todavía lo tiene en
			// pantalla. Se muestra y **la ventana no se cierra**.
			error.value = String(e);
			return false;
		} finally {
			enviando.value = false;
		}
	}

	/**
	 * Deshace el último envío: lo saca de la cola y devuelve lo escrito.
	 *
	 * Devuelve el borrador para que la ventana lo vuelva a abrir. Si ya salió
	 * —la cuenta regresiva llegó a cero, o el equipo tardó— devuelve `null` y
	 * quien llama no tiene nada que ofrecer: prometer deshacer algo que ya se
	 * mandó es peor que no ofrecerlo.
	 */
	async function deshacerEnvio(): Promise<Borrador | null> {
		const pendiente = enCamino.value;
		if (!pendiente || quedan(pendiente.hasta, new Date()) === 0) {
			enCamino.value = null;
			return null;
		}

		try {
			await invoke('descartar_saliente', { id: pendiente.id });
			enCamino.value = null;
			await cargarSalida();
			return pendiente.borrador;
		} catch (e) {
			// Si no se pudo sacar de la cola, es porque ya salió o porque el
			// servicio no contesta. En los dos casos lo que **no** hay que hacer
			// es devolver el borrador: reabrirlo haría creer que no se mandó.
			error.value = String(e);
			enCamino.value = null;
			return null;
		}
	}

	/** Deja de ofrecer deshacer, sin tocar el mensaje. */
	function olvidarEnvio() {
		enCamino.value = null;
	}

	/** Saca un mensaje de la cola. Se pierde lo escrito. */
	async function descartarSaliente(id: string) {
		try {
			await invoke('descartar_saliente', { id });
			await cargarSalida();
		} catch (e) {
			error.value = String(e);
		}
	}

	return {
		cuentas,
		combinada,
		sinLeerEnTotal,
		salientes,
		enviando,
		enviar,
		enCamino,
		deshacerEnvio,
		olvidarEnvio,
		descartarSaliente,
		viendoPospuestos,
		pospuestos,
		cargandoPospuestos,
		pospuestoReciente,
		verPospuestos,
		posponer,
		cancelarPosponer,
		deshacerPosponer,
		olvidarPosponer,
		cargarSalida,
		elegida,
		casillas,
		casilla,
		mensajes,
		visibles,
		consulta,
		queSeVe,
		buscandoEnElServidor,
		escribirEnElBuscador,
		limpiarBusqueda,
		buscarEnElServidor,
		abierto,
		cuerpo,
		cargandoLista,
		cargandoMensaje,
		error,
		sinPermiso,
		pedirPermisoDeNuevo,
		cargarCuentas,
		refresh,
		syncStatuses,
		refreshFailures,
		loadSyncStatus,
		onSyncStatusChanged,
		reload,
		cargarMensajes,
		elegir,
		elegirCasilla,
		abrir,
		cerrar,
		marcarLeido,
		removeFromMailbox,
	};
}
