<script lang="ts" setup>
import { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import { Chip, Popover, PopoverContent, PopoverTrigger } from '@vasakgroup/vue-libvasak';
import { ref } from 'vue';
import { interpolar } from '@/tools/interpolar';
import type { SmimeView } from '@/tools/smime';

/**
 * Los distintivos de un mensaje firmado o cifrado.
 *
 * **Informativos, no de alarma.** Hay dos pastillas de firma, según el veredicto
 * que decide `tools/smime.ts` (vasak-mail#109):
 *
 * - `trusted` — «Firma verificada»: la firma cerró y su certificado ancla en una
 *   autoridad de confianza de la cuenta. Es el distintivo **positivo**.
 * - `untrusted` — «Firmado, no verificado»: la firma es íntegra y liga al
 *   remitente, pero nadie comprobó que una autoridad respalde el certificado. No
 *   es un error ni una garantía.
 *
 * Las dos son neutras —ni rojo ni verde ni escudo, igual que `AuthBadges`—: lo
 * que distingue el veredicto es la etiqueta y la explicación a un clic, no el
 * color (decisión #8). El cifrado que no se pudo abrir **no** está acá: ése no es
 * un dato al margen sino que el mensaje no se puede leer, y lo dice un aviso
 * donde iría el texto.
 */
defineProps<{ view: SmimeView }>();

const { t } = useI18n();

/** Si está abierta la explicación de la firma. */
const explaining = ref(false);
</script>

<template>
  <!-- `flex-wrap` y `min-w-0`: en una ventana angosta las dos pastillas pasan a
       renglones y la del firmante largo se corta con puntos suspensivos, sin
       desbordar. El contenedor es el del panel, no la pantalla. -->
  <div v-if="view.signature || view.encryption === 'opened'" class="flex min-w-0 flex-wrap gap-2 pt-1">
    <Chip
      v-if="view.encryption === 'opened'"
      :label="t('smime.cifrado')"
      icon="channel-secure-symbolic"
      :title="t('smime.cifradoPorQue')" />

    <!-- La firma: una pastilla por veredicto. `trusted` muestra «Firma
         verificada» con su explicación; `untrusted`, «Firmado, no verificado».
         El firmante siempre está cuando hay veredicto (salen de la misma firma),
         pero `view.signer ?? ''` deja el tipo como `string` sin cambiar nada. -->
    <Popover v-if="view.signature === 'trusted'" v-model:open="explaining">
      <PopoverTrigger as-child>
        <Chip
          interactive
          :label="interpolar(t('smime.firmadoValido'), view.signer ?? '')"
          icon="emblem-ok-symbolic"
          :title="interpolar(t('smime.firmadoValido'), view.signer ?? '')" />
      </PopoverTrigger>
      <PopoverContent
        side="bottom"
        align="start"
        padding="sm"
        :label="t('smime.firmaValidaTitulo')"
        class="w-72 max-w-full">
        <p class="font-semibold text-label-s">{{ t('smime.firmaValidaTitulo') }}</p>
        <p class="mt-1 break-words text-body-s">{{ t('smime.firmaValidaPorQue') }}</p>
      </PopoverContent>
    </Popover>

    <Popover v-else-if="view.signature === 'untrusted'" v-model:open="explaining">
      <PopoverTrigger as-child>
        <Chip
          interactive
          :label="interpolar(t('smime.firmadoNoVerificado'), view.signer ?? '')"
          icon="application-certificate-symbolic"
          :title="interpolar(t('smime.firmadoNoVerificado'), view.signer ?? '')" />
      </PopoverTrigger>
      <PopoverContent side="bottom" align="start" padding="sm" :label="t('smime.firmaTitulo')" class="w-72 max-w-full">
        <p class="font-semibold text-label-s">{{ t('smime.firmaTitulo') }}</p>
        <p class="mt-1 break-words text-body-s">{{ t('smime.firmaPorQue') }}</p>
      </PopoverContent>
    </Popover>
  </div>
</template>
