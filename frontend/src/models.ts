/** Friendly labels for Ollama model ids shown in the chat UI. */
export function chatModelLabel(name: string): string {
  if (name.startsWith("llama3.2")) return "Llama 3.2";
  if (name.startsWith("qwen")) return "Qwen 2.5";
  if (name.startsWith("deepseek-r1")) {
    if (name.includes(":32b") || name.includes("32b")) return "DeepSeek R1 32B";
    if (name.includes(":14b") || name.includes("14b")) return "DeepSeek R1 14B";
    if (name.includes(":8b") || name.includes("8b")) return "DeepSeek R1 8B";
    if (name.includes(":7b") || name.includes("7b")) return "DeepSeek R1 7B";
    return "DeepSeek R1";
  }
  if (name.startsWith("deepseek")) return "DeepSeek";
  return name;
}
