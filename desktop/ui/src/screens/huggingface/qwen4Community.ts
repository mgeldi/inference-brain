// Reviewed GGUF artifacts and their immutable model cards. Both publishers ran their files on
// llama.cpp. PolyStrata's published two-shard UD-Q4_K_XL layout also matches the Heretic edit.
export const openUncensored = {
  label: 'Qwen4-35B-A3B Uncensored · Q4_K_M',
  repo: 'OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF',
  file: 'Qwen4-35B-A3B-Uncensored-Q4_K_M.gguf',
  source: 'https://huggingface.co/OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF/blob/81a0b3d826fcfb27cdc3a04ee91df94218a451d7/README.md',
  reviewedShards: ['15de1f950864ffa55ab2dcfe1da06addb69cff87e83538afed2165024d329e05'],
} as const;

// The publisher renamed the repository for its third edition and kept the reviewed files under `v1/`.
export const heretic = {
  label: 'Qwen4-35B-A3B Uncensored Heretic · UD-Q4_K_XL',
  repo: 'OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF',
  file: 'v1/Qwen4-35B-A3B-Uncensored-Heretic-UD-Q4_K_XL-00001-of-00002.gguf',
  source: 'https://huggingface.co/OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-v3-GGUF/blob/a31d2884817f3a887bf3df014d9ac4106a287b18/v1/README.md',
  reviewedShards: [
    '5ce6099143f69a193b3e7c4e4a8d8ebb23402446ef4c863132f8d81e416db56b',
    '419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4',
  ],
} as const;
