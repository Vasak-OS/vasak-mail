<script lang="ts" setup>
import { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import { Chip, Popover, PopoverContent, PopoverTrigger } from '@vasakgroup/vue-libvasak';
import { ref } from 'vue';
import type { AuthView } from '@/tools/autenticacion';

/**
 * El distintivo «autenticado» de un mensaje cuya autenticación de remitente
 * (SPF/DKIM/DMARC) pasó. Informativo, como los de PGP y S/MIME: sin tilde verde,
 * y la explicación a un clic. Qué dice y por qué: `tools/autenticacion.ts`.
 *
 * El caso contrario —el remitente falsificado— no es un distintivo acá: lo dice
 * un aviso donde se lee el remitente, no un adorno al lado.
 */
defineProps<{ view: AuthView }>();

const { t } = useI18n();
const explaining = ref(false);

/** El resultado de un método en palabras, con `other`/desconocido como respaldo. */
const RESULT_KEYS = {
	pass: 'Pasa',
	fail: 'Falla',
	softfail: 'Debil',
	neutral: 'Neutral',
	none: 'Sin',
	temperror: 'Error',
	permerror: 'Error',
	other: 'Sin',
} as const;

function metodoTexto(valor: string | null): string {
	if (!valor) return '';
	const clave = RESULT_KEYS[valor as keyof typeof RESULT_KEYS] ?? 'Sin';
	return t(`autenticacion.resultado${clave}`);
}
</script>

<template>
  <div v-if="view.verdict === 'authenticated'" class="flex min-w-0 flex-wrap gap-2 pt-1">
    <Popover v-model:open="explaining">
      <PopoverTrigger as-child>
        <Chip
          interactive
          :label="t('autenticacion.autenticado')"
          icon="security-high-symbolic"
          :title="t('autenticacion.autenticado')" />
      </PopoverTrigger>
      <PopoverContent
        side="bottom"
        align="start"
        padding="sm"
        :label="t('autenticacion.titulo')"
        class="w-72 max-w-full">
        <p class="font-semibold text-label-s">{{ t('autenticacion.autenticado') }}</p>
        <p class="mt-1 break-words text-body-s">{{ t('autenticacion.autenticadoPorQue') }}</p>
        <dl class="mt-2 flex flex-col gap-1 text-body-xs text-tx-muted">
          <div v-if="view.dmarc" class="flex justify-between gap-2">
            <dt>DMARC</dt>
            <dd>{{ metodoTexto(view.dmarc) }}</dd>
          </div>
          <div v-if="view.spf" class="flex justify-between gap-2">
            <dt>SPF</dt>
            <dd>{{ metodoTexto(view.spf) }}</dd>
          </div>
          <div v-if="view.dkim" class="flex justify-between gap-2">
            <dt>DKIM</dt>
            <dd>{{ metodoTexto(view.dkim) }}</dd>
          </div>
        </dl>
      </PopoverContent>
    </Popover>
  </div>
</template>
