import { call, del, failure, json, post, raw, text } from "../lib.mjs";

export default [
  call("reply_to_customer_review", { review_id: "rev1", response_body: "Thanks!" }, [
    post(
      "/customerReviewResponses",
      json({
        data: {
          type: "customerReviewResponses",
          id: "r1",
          attributes: { responseBody: "Thanks!", state: "PENDING_PUBLISH" },
        },
      }),
    ),
  ]),
  call("reply_to_customer_review", { review_id: "a/b", response_body: "Dank — “schön” 👍" }, [
    post(
      "/customerReviewResponses",
      json({ data: { type: "customerReviewResponses", id: "r2" } }, 201),
    ),
  ]),
  call("reply_to_customer_review", { review_id: "rev1", response_body: "" }),
  call("reply_to_customer_review", { review_id: "rev1" }),
  call("reply_to_customer_review", { response_body: "x" }),
  call("reply_to_customer_review", { review_id: 1, response_body: "x" }),
  call("reply_to_customer_review", { review_id: "rev1", response_body: "x" }, [
    post("/customerReviewResponses", failure(409, "ENTITY_ERROR")),
  ]),
  call("reply_to_customer_review", { review_id: "rev1", response_body: "x" }, [
    post("/customerReviewResponses", json({})),
  ]),
  call("delete_customer_review_response", { response_id: "r1" }, [
    del("/customerReviewResponses/r1", text("", 204)),
  ]),
  call("delete_customer_review_response", { response_id: "a b/c" }, [
    del("/customerReviewResponses/a%20b%2Fc", text("", 204)),
  ]),
  call("delete_customer_review_response", { response_id: "r1" }, [
    del("/customerReviewResponses/r1", failure(404, "NOT_FOUND")),
  ]),
  call("delete_customer_review_response", {}),
  call("delete_customer_review_response", { response_id: 5 }),
];
