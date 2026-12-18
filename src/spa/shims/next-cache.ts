export function revalidatePath(_path: string, _type?: "layout" | "page") {
  // No-op in static SPA; navigation refresh handles workspace reloads.
}

export function revalidateTag(_tag: string) {
  // No-op in static SPA.
}
