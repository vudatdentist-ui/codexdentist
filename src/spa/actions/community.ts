import { runFormAction } from "../api";

export async function createCommunityPostAction(formData: FormData) {
  await runFormAction("/actions/community/createCommunityPostAction", formData, {
    basePath: "/community",
    successNotice: "community-post-created",
    errorNotice: "community-database",
  });
}

export async function addCommunityCommentAction(formData: FormData) {
  await runFormAction("/actions/community/addCommunityCommentAction", formData, {
    basePath: "/community",
    successNotice: "community-comment-added",
    errorNotice: "community-database",
  });
}

export async function deleteCommunityPostAction(formData: FormData) {
  await runFormAction("/actions/community/deleteCommunityPostAction", formData, {
    basePath: "/community",
    successNotice: "community-post-deleted",
    errorNotice: "community-database",
  });
}
