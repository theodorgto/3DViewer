import typescriptEslint from "typescript-eslint";

const noComments = {
    meta: {
        type: "suggestion",
        docs: { description: "Disallow comments; record decisions in docs/adr instead" },
        messages: {
            comment: "Comments are banned. Make the code self-explanatory, record decisions in docs/adr, or file an issue. Run /delete-comment for the process.",
        },
        schema: [],
    },
    create(context) {
        return {
            Program() {
                for (const comment of context.sourceCode.getAllComments()) {
                    if (comment.type !== "Shebang") {
                        context.report({ loc: comment.loc, messageId: "comment" });
                    }
                }
            },
        };
    },
};

export default [{
    ignores: ["dist/**", "out/**", "bin/**", ".vscode-test/**"],
}, {
    files: ["**/*.ts"],
}, {
    plugins: {
        "@typescript-eslint": typescriptEslint.plugin,
        local: { rules: { "no-comments": noComments } },
    },

    languageOptions: {
        parser: typescriptEslint.parser,
        ecmaVersion: 2022,
        sourceType: "module",
    },

    rules: {
        "@typescript-eslint/naming-convention": ["warn", {
            selector: "import",
            format: ["camelCase", "PascalCase"],
        }],

        curly: "warn",
        eqeqeq: "warn",
        "no-throw-literal": "warn",
        semi: "warn",
        "local/no-comments": "error",
    },
}];
