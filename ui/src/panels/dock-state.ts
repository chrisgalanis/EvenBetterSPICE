// Which extra tab of the bottom dock is shown instead of the scope ('none' = scope/bode/fft).
import { signal } from '@preact/signals';
import { rememberPref } from '@/state/ui';

export const dockExtra = signal<'none' | 'logic' | 'console' | 'diagnostics' | 'activity' | 'modules' | 'chat' | 'firmware' | 'guide'>('none');
rememberPref('dockTab', dockExtra, v => ['none', 'logic', 'console', 'diagnostics', 'activity', 'modules'].includes(v as string));
