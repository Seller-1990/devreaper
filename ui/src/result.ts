// App tools always return structured content. Never infer a successful action
// from an empty response, or treat an error envelope as a live snapshot.
export function toolResult<T>(result: unknown): T {
  const reply = result as {
    isError?: boolean;
    structuredContent?: T & { ok?: boolean; message?: string };
    content?: Array<{ text?: string }>;
  } | undefined;
  const data = reply?.structuredContent;
  if (reply?.isError || !data || typeof data !== 'object' || Array.isArray(data)
      || !Object.keys(data).length) {
    throw new Error(data?.message || reply?.content?.[0]?.text || 'Missing tool result');
  }
  return data;
}
