//! Machine-readable catalog of supported utility classes.

/// Metadata for one utility family in the parser catalog.
///
/// # Example
///
/// ```rust
/// use rui_style::UtilityInfo;
///
/// let info = UtilityInfo {
///     group: "spacing",
///     pattern: "p-<spacing>",
///     example: "p-4",
///     description: "Sets padding on all edges.",
/// };
/// assert_eq!(info.example, "p-4");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UtilityInfo {
    /// Group name such as `layout`, `spacing`, or `typography`.
    pub group: &'static str,
    /// Human-readable syntax pattern for the utility family.
    pub pattern: &'static str,
    /// A concrete valid class accepted by the parser with the default theme.
    pub example: &'static str,
    /// Short English description of the effect.
    pub description: &'static str,
}

/// Returns the complete catalog of supported utilities for documentation and the CLI.
///
/// # Example
///
/// ```rust
/// use rui_style::utility_catalog;
///
/// let catalog = utility_catalog();
/// assert!(catalog.iter().any(|entry| entry.example == "p-4"));
/// ```
pub fn utility_catalog() -> &'static [UtilityInfo] {
    UTILITY_CATALOG
}

const UTILITY_CATALOG: &[UtilityInfo] = &[
    UtilityInfo {
        group: "layout",
        pattern: "block",
        example: "block",
        description: "Sets display to block.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inline",
        example: "inline",
        description: "Sets display to inline.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inline-block",
        example: "inline-block",
        description: "Sets display to inline-block.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "flex",
        example: "flex",
        description: "Sets display to flex.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inline-flex",
        example: "inline-flex",
        description: "Sets display to inline-flex.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "grid",
        example: "grid",
        description: "Sets display to grid.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inline-grid",
        example: "inline-grid",
        description: "Sets display to inline-grid.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "hidden",
        example: "hidden",
        description: "Sets display to none.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "static | relative | absolute | fixed | sticky",
        example: "relative",
        description: "Sets position.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "overflow-<value>",
        example: "overflow-hidden",
        description: "Sets horizontal and vertical overflow.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "overflow-x-<value>",
        example: "overflow-x-auto",
        description: "Sets horizontal overflow.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "overflow-y-<value>",
        example: "overflow-y-auto",
        description: "Sets vertical overflow.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "overscroll-<value>",
        example: "overscroll-contain",
        description: "Sets horizontal and vertical overscroll behavior for scroll chaining.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "overscroll-x-<value> | overscroll-y-<value>",
        example: "overscroll-y-none",
        description: "Sets horizontal or vertical overscroll behavior.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inset-<length>",
        example: "inset-0",
        description: "Sets all four insets; supports auto, fractions, full, and arbitrary lengths.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "inset-x-<length> | inset-y-<length>",
        example: "inset-x-0",
        description: "Sets horizontal or vertical insets.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "top-<length> | right-<length> | bottom-<length> | left-<length>",
        example: "top-0",
        description: "Sets one inset edge.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "z-<integer>",
        example: "z-10",
        description: "Sets the stacking order; negative values are supported.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "order-<integer> | order-first | order-last | order-none",
        example: "order-2",
        description: "Sets flex or grid order.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "object-<fit>",
        example: "object-cover",
        description: "Sets object-fit for replaced content.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "aspect-auto | aspect-square | aspect-video",
        example: "aspect-square",
        description: "Sets or clears the aspect ratio.",
    },
    UtilityInfo {
        group: "layout",
        pattern: "aspect-<ratio>",
        example: "aspect-[16/9]",
        description: "Sets an arbitrary aspect ratio.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "flex-row | flex-row-reverse | flex-col | flex-col-reverse",
        example: "flex-row",
        description: "Sets flex-direction.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "flex-wrap | flex-wrap-reverse | flex-nowrap",
        example: "flex-wrap",
        description: "Sets flex-wrap.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "flex-1 | flex-auto | flex-initial | flex-none",
        example: "flex-1",
        description: "Sets grow, shrink, and basis together.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "grow | grow-0 | shrink | shrink-0",
        example: "grow",
        description: "Sets flex-grow or flex-shrink.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "basis-<length>",
        example: "basis-1/2",
        description: "Sets flex-basis; supports auto, fractions, full, and arbitrary lengths.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "items-<value>",
        example: "items-center",
        description: "Sets align-items.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "self-<value>",
        example: "self-end",
        description: "Sets align-self.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "justify-<value>",
        example: "justify-between",
        description: "Sets justify-content.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "justify-items-<value>",
        example: "justify-items-center",
        description: "Sets justify-items.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "justify-self-<value>",
        example: "justify-self-end",
        description: "Sets justify-self.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "content-<value>",
        example: "content-center",
        description: "Sets align-content.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "gap-<length> | gap-x-<length> | gap-y-<length>",
        example: "gap-4",
        description: "Sets gaps between flex or grid children.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "grid-flow-<value>",
        example: "grid-flow-col-dense",
        description: "Sets grid auto-placement flow.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "grid-cols-<count>",
        example: "grid-cols-3",
        description: "Sets equal grid columns (1-12).",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "grid-rows-<count>",
        example: "grid-rows-2",
        description: "Sets equal grid rows (1-12).",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "grid-cols-[<tracks>] | grid-rows-[<tracks>]",
        example: "grid-cols-[200px_1fr]",
        description: "Sets explicit tracks with lengths, fr units, auto, min/max-content, and minmax().",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "col-span-<count> | row-span-<count>",
        example: "col-span-2",
        description: "Sets how many columns or rows an item spans.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "col-start-<line> | col-end-<line> | row-start-<line> | row-end-<line>",
        example: "col-start-1",
        description: "Sets explicit grid lines.",
    },
    UtilityInfo {
        group: "flex-grid",
        pattern: "col-auto | row-auto | col-start-auto | col-end-auto | row-start-auto | row-end-auto",
        example: "col-start-auto",
        description: "Clears explicit grid lines.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "p-<spacing>",
        example: "p-4",
        description: "Sets padding on all edges.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "px-<spacing> | py-<spacing>",
        example: "px-4",
        description: "Sets horizontal or vertical padding.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "pt-<spacing> | pr-<spacing> | pb-<spacing> | pl-<spacing>",
        example: "pt-4",
        description: "Sets padding on one edge.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "m-<spacing>",
        example: "m-4",
        description: "Sets margin on all edges; supports auto and negative values.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "mx-<spacing> | my-<spacing>",
        example: "mx-auto",
        description: "Sets horizontal or vertical margin.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "mt-<spacing> | mr-<spacing> | mb-<spacing> | ml-<spacing>",
        example: "mt-4",
        description: "Sets margin on one edge; negative values use a leading dash.",
    },
    UtilityInfo {
        group: "spacing",
        pattern: "space-x-<spacing> | space-y-<spacing>",
        example: "space-x-4",
        description: "Sets spacing between children; supports negative values.",
    },
    UtilityInfo {
        group: "sizing",
        pattern: "w-<size> | h-<size> | size-<size>",
        example: "w-full",
        description: "Sets width, height, or both; supports auto, full, screen, fractions, intrinsic keywords, spacing, and arbitrary lengths.",
    },
    UtilityInfo {
        group: "sizing",
        pattern: "min-w-<size> | max-w-<size> | min-h-<size> | max-h-<size>",
        example: "max-w-md",
        description: "Sets min or max constraints; max-w also supports the xs..7xl scale.",
    },
    UtilityInfo {
        group: "sizing",
        pattern: "w-[<length>]",
        example: "w-[372px]",
        description: "Sets an arbitrary length.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "font-sans | font-serif | font-mono | font-<token>",
        example: "font-sans",
        description: "Sets the font family from the theme.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "font-thin | font-light | font-normal | font-medium | font-semibold | font-bold | font-black",
        example: "font-bold",
        description: "Sets the font weight from 100 to 900.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "font-[<weight-or-family>]",
        example: "font-[550]",
        description: "Sets an arbitrary font weight or family.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-<size>",
        example: "text-lg",
        description: "Sets font size and paired line height from the theme.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-<size>/<line-height>",
        example: "text-lg/7",
        description: "Sets font size and an explicit line height.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-<color>[/<opacity>]",
        example: "text-primary/90",
        description: "Sets the foreground color with optional opacity.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-[<length>]",
        example: "text-[14px]",
        description: "Sets an arbitrary font size; percentages resolve against the inherited parent size.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-[<color>]",
        example: "text-[#0b0b0f]",
        description: "Sets an arbitrary foreground color.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "leading-<value>",
        example: "leading-normal",
        description: "Sets line height from keywords, spacing numbers, or arbitrary lengths; rem values scale with rem_px.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "tracking-<value>",
        example: "tracking-wide",
        description: "Sets letter spacing; em values scale with the element's final font size.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "italic | not-italic",
        example: "italic",
        description: "Sets or clears italic style.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "underline | line-through | no-underline",
        example: "underline",
        description: "Sets or clears text decoration.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-left | text-center | text-right | text-justify",
        example: "text-center",
        description: "Sets horizontal text alignment.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "truncate",
        example: "truncate",
        description: "Enables ellipsis, nowrap, and hidden overflow.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "text-ellipsis | text-clip",
        example: "text-ellipsis",
        description: "Sets text-overflow.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "whitespace-<value>",
        example: "whitespace-nowrap",
        description: "Sets white-space behavior.",
    },
    UtilityInfo {
        group: "typography",
        pattern: "line-clamp-<count> | line-clamp-none",
        example: "line-clamp-2",
        description: "Clamps or unclamps the number of text lines.",
    },
    UtilityInfo {
        group: "background",
        pattern: "bg-<color>[/<opacity>]",
        example: "bg-primary/90",
        description: "Sets background color with optional opacity.",
    },
    UtilityInfo {
        group: "background",
        pattern: "bg-[<color>]",
        example: "bg-[#0b0b0f]",
        description: "Sets an arbitrary background color.",
    },
    UtilityInfo {
        group: "background",
        pattern: "bg-none",
        example: "bg-none",
        description: "Clears gradient stops.",
    },
    UtilityInfo {
        group: "gradient",
        pattern: "bg-linear-to-<direction>",
        example: "bg-linear-to-r",
        description: "Sets the linear gradient direction.",
    },
    UtilityInfo {
        group: "gradient",
        pattern: "from-<color> | via-<color> | to-<color>",
        example: "from-primary",
        description: "Sets gradient stop colors with optional opacity.",
    },
    UtilityInfo {
        group: "gradient",
        pattern: "from-<percent> | via-<percent> | to-<percent>",
        example: "from-10%",
        description: "Sets gradient stop positions.",
    },
    UtilityInfo {
        group: "border",
        pattern: "border | border-<width> | border-none",
        example: "border-2",
        description: "Sets all border widths.",
    },
    UtilityInfo {
        group: "border",
        pattern: "border-t-<width> | border-r-<width> | border-b-<width> | border-l-<width>",
        example: "border-t-2",
        description: "Sets one border side width; x and y set both sides, and per-side colors are not supported.",
    },
    UtilityInfo {
        group: "border",
        pattern: "border-<color>[/<opacity>]",
        example: "border-red-500",
        description: "Sets border color.",
    },
    UtilityInfo {
        group: "rounded",
        pattern: "rounded | rounded-<radius>",
        example: "rounded-lg",
        description: "Sets all corner radii from px or theme tokens.",
    },
    UtilityInfo {
        group: "rounded",
        pattern: "rounded-t-<radius> | rounded-r-<radius> | rounded-b-<radius> | rounded-l-<radius>",
        example: "rounded-t-lg",
        description: "Sets corner radii on one side.",
    },
    UtilityInfo {
        group: "rounded",
        pattern: "rounded-tl-<radius> | rounded-tr-<radius> | rounded-br-<radius> | rounded-bl-<radius>",
        example: "rounded-tl-md",
        description: "Sets one corner radius.",
    },
    UtilityInfo {
        group: "rounded",
        pattern: "rounded-[<length>]",
        example: "rounded-[6px]",
        description: "Sets an arbitrary radius on all corners.",
    },
    UtilityInfo {
        group: "ring",
        pattern: "ring | ring-<width>",
        example: "ring-2",
        description: "Sets focus-ring width.",
    },
    UtilityInfo {
        group: "ring",
        pattern: "ring-<color>[/<opacity>]",
        example: "ring-primary",
        description: "Sets focus-ring color.",
    },
    UtilityInfo {
        group: "ring",
        pattern: "ring-offset-<width>",
        example: "ring-offset-2",
        description: "Sets focus-ring offset width; offset colors are not supported.",
    },
    UtilityInfo {
        group: "outline",
        pattern: "outline | outline-<width> | outline-none",
        example: "outline-2",
        description: "Sets or clears outline width.",
    },
    UtilityInfo {
        group: "outline",
        pattern: "outline-<color>[/<opacity>]",
        example: "outline-primary",
        description: "Sets outline color.",
    },
    UtilityInfo {
        group: "outline",
        pattern: "outline-offset-<width>",
        example: "outline-offset-2",
        description: "Sets outline offset.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "shadow | shadow-<token> | shadow-none",
        example: "shadow-lg",
        description: "Sets box shadows from the theme.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "shadow-[<shadows>]",
        example: "shadow-[0_1px_2px_black]",
        description: "Sets an arbitrary box-shadow list.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "opacity-<value>",
        example: "opacity-50",
        description: "Sets element opacity from 0 to 100 or an arbitrary factor.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "blur | blur-<token> | blur-none",
        example: "blur-md",
        description: "Sets blur radius.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "blur-[<length>]",
        example: "blur-[2px]",
        description: "Sets an arbitrary blur radius.",
    },
    UtilityInfo {
        group: "effects",
        pattern: "backdrop-blur | backdrop-blur-<token> | backdrop-blur-none",
        example: "backdrop-blur-md",
        description: "Sets backdrop blur radius.",
    },
    UtilityInfo {
        group: "transform",
        pattern: "translate-x-<length> | translate-y-<length>",
        example: "translate-x-2",
        description: "Sets translation; supports fractions, full, and negative values.",
    },
    UtilityInfo {
        group: "transform",
        pattern: "scale-<percent> | scale-x-<percent> | scale-y-<percent>",
        example: "scale-95",
        description: "Sets scale factors; a bare scale sets both axes.",
    },
    UtilityInfo {
        group: "transform",
        pattern: "rotate-<degrees>",
        example: "rotate-45",
        description: "Sets rotation; negative values and arbitrary deg values are supported.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "transition | transition-<properties> | transition-none",
        example: "transition-colors",
        description: "Sets the transitioned property flags and implicit 150 ms duration and easing.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "transition-[<properties>]",
        example: "transition-[color,box-shadow]",
        description: "Sets transitioned property flags from a comma-separated property list.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "duration-<milliseconds>",
        example: "duration-150",
        description: "Sets transition duration.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "delay-<milliseconds>",
        example: "delay-75",
        description: "Sets transition delay.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "ease-<token>",
        example: "ease-out",
        description: "Sets the transition timing function from the theme.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "ease-[<timing-function>]",
        example: "ease-[cubic-bezier(0.4,0,0.2,1)]",
        description: "Sets an arbitrary timing function.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "ease-spring | ease-[spring(<stiffness>,<damping>,<mass>)]",
        example: "ease-spring",
        description: "Sets a spring timing function; the duration comes from the spring's settling time.",
    },
    UtilityInfo {
        group: "transition",
        pattern: "transition-layout",
        example: "transition-layout",
        description: "Animates the node from its previous to its new layout bounds; opt-in, not part of transition or transition-all.",
    },
    UtilityInfo {
        group: "animation",
        pattern: "animate-<token> | animate-none",
        example: "animate-spin",
        description: "Sets or clears an animation from the theme.",
    },
    UtilityInfo {
        group: "animation",
        pattern: "animate-in | animate-out",
        example: "animate-in",
        description: "Animates from or to the fade, zoom, and slide values of the element.",
    },
    UtilityInfo {
        group: "animation",
        pattern: "fade-in-<percent> | fade-out-<percent>",
        example: "fade-in-0",
        description: "Sets the start opacity of animate-in or the end opacity of animate-out.",
    },
    UtilityInfo {
        group: "animation",
        pattern: "zoom-in-<percent> | zoom-out-<percent>",
        example: "zoom-in-95",
        description: "Sets the start scale of animate-in or the end scale of animate-out.",
    },
    UtilityInfo {
        group: "animation",
        pattern: "slide-in-from-<side>-<spacing> | slide-out-to-<side>-<spacing>",
        example: "slide-in-from-top-2",
        description: "Sets the start offset of animate-in or the end offset of animate-out.",
    },
    UtilityInfo {
        group: "interaction",
        pattern: "cursor-<value>",
        example: "cursor-pointer",
        description: "Sets the cursor style.",
    },
    UtilityInfo {
        group: "interaction",
        pattern: "select-<value>",
        example: "select-none",
        description: "Sets text selection behavior.",
    },
    UtilityInfo {
        group: "interaction",
        pattern: "pointer-events-<value>",
        example: "pointer-events-none",
        description: "Enables or disables pointer events.",
    },
    UtilityInfo {
        group: "interaction",
        pattern: "group",
        example: "group",
        description: "Marks the element as a group for group-hover variants.",
    },
];
