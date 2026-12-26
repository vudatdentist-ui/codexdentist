import { runFormAction } from "../api";

/** What the person is told when an action is refused rather than broken. */
const refused = {
  400: "community-missing",
  403: "community-denied",
  404: "community-not-found",
};

export async function createCommunityPostAction(formData: FormData) {
  await runFormAction("/actions/community/createCommunityPostAction", formData, {
    basePath: "/community",
    successNotice: "community-created",
    errorNotice: "community-database",
    statusNotices: refused,
  });
}

export async function addCommunityCommentAction(formData: FormData) {
  await runFormAction("/actions/community/addCommunityCommentAction", formData, {
    basePath: "/community",
    successNotice: "community-commented",
    errorNotice: "community-database",
    statusNotices: { ...refused, 400: "community-comment-missing" },
  });
}

export async function deleteCommunityPostAction(formData: FormData) {
  await runFormAction("/actions/community/deleteCommunityPostAction", formData, {
    basePath: "/community",
    successNotice: "community-deleted",
    errorNotice: "community-database",
    statusNotices: refused,
  });
}
