#ifndef GGML_VK_RTE_GLSL
#define GGML_VK_RTE_GLSL

#if RTE16
#extension GL_EXT_spirv_intrinsics : enable
spirv_execution_mode(capabilities = [4467], 4462, 16); // RoundingModeRTE, 16 bits
#endif // RTE16

#endif // GGML_VK_RTE_GLSL
