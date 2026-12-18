/// Test fixture with Unicode and CRLF line endings for the view! position test.
fn crlf_view() -> impl View {
    view! {
        /*πππ*/ <div class="flex" test_id="crlf-root">
            /*ñ*/ <span class="text-sm" test_id="crlf-child">"AπBπC"</span>
        </div>
    }
}
