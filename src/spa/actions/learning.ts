import { runFormAction } from "../api";

export async function createLearningContentAction(formData: FormData) {
  await runFormAction("/actions/learning/createLearningContentAction", formData, {
    basePath: "/learning",
    successNotice: "learning-content-created",
    errorNotice: "learning-database",
  });
}

export async function assignLearningContentAction(formData: FormData) {
  await runFormAction("/actions/learning/assignLearningContentAction", formData, {
    basePath: "/learning",
    successNotice: "learning-assigned",
    errorNotice: "learning-database",
  });
}

export async function updateLearningEnrollmentStatusAction(formData: FormData) {
  await runFormAction("/actions/learning/updateLearningEnrollmentStatusAction", formData, {
    basePath: "/learning",
    successNotice: "learning-enrollment-updated",
    errorNotice: "learning-database",
  });
}
