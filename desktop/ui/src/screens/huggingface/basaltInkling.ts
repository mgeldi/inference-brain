// The engine catalog and the download picker use the same published Basalt artifacts.
export const basaltInklingPacks = [
  {
    label: 'Inkling 2 Mini', quant: 'NVFP4-MX8', repo: 'jesdga/Inkling-2-Mini-Basalt',
    file: 'Inkling-2-Mini-NVFP4-MX8.basalt', kv: 'fp8', compatibleSince: '0.5.6',
    provenance: 'upstream-default', source: 'https://huggingface.co/jesdga/Inkling-2-Mini-Basalt/blob/9a5ef396a53796613dac88d671324d4d987e349c/README.md',
  },
  {
    label: 'Inkling 2 Mini Uncensored', quant: 'NVFP4-MX8 · DFlash 2', repo: 'ykarout/Inkling-2-Mini-Uncensored-Basalt',
    file: 'Inkling-2-Mini-Uncensored-NVFP4-MX8-DFlash2.basalt', kv: 'int8', compatibleSince: '0.6.0',
    provenance: 'community', source: 'https://huggingface.co/ykarout/Inkling-2-Mini-Uncensored-Basalt/blob/520be7e287f52ca33282d540cd667fffeb16003f/README.md',
  },
  {
    label: 'Inkling 2 Mini', quant: 'NVFP4', repo: 'nathaninline/Inkling-2-Mini-NVFP4-Basalt',
    file: 'Inkling-2-Mini-NVFP4.basalt', kv: 'fp8', compatibleSince: '0.6.0',
    provenance: 'community', source: 'https://huggingface.co/nathaninline/Inkling-2-Mini-NVFP4-Basalt/blob/362d4b0db92b8f934cf0d0e317f4cb2180c035f2/README.md',
  },
] as const;
