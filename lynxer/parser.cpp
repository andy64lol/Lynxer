#include "parser.hpp"
#include "errorcodes.hpp"

#include "error.hpp"
#include "exports.hpp"
#include "platform.hpp"
#include "types.hpp"

#include <algorithm>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iostream>
#include <iterator>
#include <sstream>
#include <unordered_set>

namespace lynxer {

namespace {

// Case-insensitive test for the `winAPI` namespace prefix, so
// `winAPI.getProcessId()` and `winapi.getProcessId()` both fold to a flat call.
bool isWinApiPrefix(const std::string& name) {
    if (name.size() != 6) {
        return false;
    }
    const char* expected = "winapi";
    for (std::size_t index = 0; index < 6; ++index) {
        char character = name[index];
        if (character >= 'A' && character <= 'Z') {
            character = static_cast<char>(character - 'A' + 'a');
        }
        if (character != expected[index]) {
            return false;
        }
    }
    return true;
}

struct MacroDefinition {
    std::string name;
    bool isPublic = false;
    std::vector<std::string> codeblockParameters;
    std::vector<Token> body;
    Token location{TokenKind::End, "", 1, 1};
};

bool isMacroSymbol(const Token& token, const std::string& text) {
    return token.kind == TokenKind::Symbol && token.text == text;
}

bool isMacroIdentifier(const Token& token, const std::string& text) {
    return token.kind == TokenKind::Identifier && token.text == text;
}

std::size_t matchingDelimiter(const std::vector<Token>& tokens,
                              std::size_t open, const std::string& left,
                              const std::string& right) {
    int depth = 0;
    for (std::size_t i = open; i < tokens.size(); ++i) {
        if (isMacroSymbol(tokens[i], left)) {
            ++depth;
        } else if (isMacroSymbol(tokens[i], right) && --depth == 0) {
            return i;
        }
    }
    return tokens.size();
}

bool parseMacroBlockNames(const std::vector<Token>& tokens, std::size_t open,
                          std::vector<std::string>& names,
                          std::size_t& close) {
    close = matchingDelimiter(tokens, open, "{", "}");
    if (close == tokens.size() || close + 1 >= tokens.size() ||
        !isMacroSymbol(tokens[close + 1], "{")) {
        return false;
    }
    std::size_t cursor = open + 1;
    while (cursor < close) {
        if (tokens[cursor].kind != TokenKind::Identifier) {
            return false;
        }
        names.push_back(tokens[cursor++].text);
        if (cursor == close) {
            break;
        }
        if (!isMacroSymbol(tokens[cursor++], ",")) {
            return false;
        }
    }
    return true;
}

std::vector<MacroDefinition> collectMacroDefinitions(
    const std::vector<Token>& tokens, std::vector<bool>* removed = nullptr) {
    std::vector<MacroDefinition> definitions;
    if (removed != nullptr) {
        removed->assign(tokens.size(), false);
    }
    int braceDepth = 0;
    for (std::size_t i = 0; i + 1 < tokens.size();) {
        const bool isPublic = isMacroIdentifier(tokens[i], "pub") &&
                              isMacroIdentifier(tokens[i + 1], "macro");
        const bool isMacro = isMacroIdentifier(tokens[i], "macro");
        if (braceDepth == 0 && (isPublic || isMacro)) {
            const std::size_t start = i;
            std::size_t cursor = i + (isPublic ? 2 : 1);
            if (cursor + 4 >= tokens.size() ||
                tokens[cursor].kind != TokenKind::Identifier ||
                !isMacroSymbol(tokens[cursor + 1], "!") ||
                !isMacroSymbol(tokens[cursor + 2], "(") ||
                !isMacroSymbol(tokens[cursor + 3], "*") ||
                !isMacroIdentifier(tokens[cursor + 4], "args")) {
                throw SourceError("expected macro declaration 'macro name!(*args){...}'",
                                  tokens[i].line, tokens[i].column);
            }
            const std::size_t paramsClose =
                matchingDelimiter(tokens, cursor + 2, "(", ")");
            if (paramsClose == tokens.size() ||
                paramsClose != cursor + 5) {
                throw SourceError("macro declarations must use the variadic parameter '*args'",
                                  tokens[cursor].line, tokens[cursor].column);
            }
            MacroDefinition definition;
            definition.name = tokens[cursor].text;
            definition.isPublic = isPublic;
            definition.location = tokens[cursor];
            cursor = paramsClose + 1;

            while (cursor < tokens.size() &&
                   isMacroSymbol(tokens[cursor], "{")) {
                std::vector<std::string> names;
                std::size_t close = tokens.size();
                if (!parseMacroBlockNames(tokens, cursor, names, close)) {
                    break;
                }
                for (const std::string& name : names) {
                    if (std::find(definition.codeblockParameters.begin(),
                                  definition.codeblockParameters.end(), name) !=
                        definition.codeblockParameters.end()) {
                        throw SourceError("duplicate macro codeblock parameter '" +
                                              name + "'",
                                          tokens[cursor].line,
                                          tokens[cursor].column);
                    }
                    definition.codeblockParameters.push_back(name);
                }
                cursor = close + 1;
            }
            if (cursor >= tokens.size() ||
                !isMacroSymbol(tokens[cursor], "{")) {
                throw SourceError("expected macro body", tokens[cursor - 1].line,
                                  tokens[cursor - 1].column);
            }
            const std::size_t bodyClose =
                matchingDelimiter(tokens, cursor, "{", "}");
            if (bodyClose == tokens.size()) {
                throw SourceError("unterminated macro body",
                                  tokens[cursor].line, tokens[cursor].column);
            }
            definition.body.assign(tokens.begin() +
                                       static_cast<std::ptrdiff_t>(cursor + 1),
                                   tokens.begin() +
                                       static_cast<std::ptrdiff_t>(bodyClose));
            definitions.push_back(std::move(definition));
            if (removed != nullptr) {
                std::fill(removed->begin() + static_cast<std::ptrdiff_t>(start),
                          removed->begin() +
                              static_cast<std::ptrdiff_t>(bodyClose + 1),
                          true);
            }
            i = bodyClose + 1;
            continue;
        }
        if (isMacroSymbol(tokens[i], "{")) {
            ++braceDepth;
        } else if (isMacroSymbol(tokens[i], "}")) {
            --braceDepth;
        }
        ++i;
    }
    return definitions;
}

std::vector<std::vector<Token>> splitMacroArguments(
    const std::vector<Token>& tokens, std::size_t open, std::size_t close) {
    std::vector<std::vector<Token>> arguments;
    if (close == open + 1) {
        return arguments;
    }
    std::size_t start = open + 1;
    int parens = 0;
    int braces = 0;
    int brackets = 0;
    for (std::size_t i = start; i < close; ++i) {
        if (isMacroSymbol(tokens[i], "(")) ++parens;
        else if (isMacroSymbol(tokens[i], ")")) --parens;
        else if (isMacroSymbol(tokens[i], "{")) ++braces;
        else if (isMacroSymbol(tokens[i], "}")) --braces;
        else if (isMacroSymbol(tokens[i], "[")) ++brackets;
        else if (isMacroSymbol(tokens[i], "]")) --brackets;
        else if (isMacroSymbol(tokens[i], ",") && parens == 0 &&
                 braces == 0 && brackets == 0) {
            arguments.emplace_back(tokens.begin() +
                                       static_cast<std::ptrdiff_t>(start),
                                   tokens.begin() +
                                       static_cast<std::ptrdiff_t>(i));
            start = i + 1;
        }
    }
    arguments.emplace_back(tokens.begin() + static_cast<std::ptrdiff_t>(start),
                           tokens.begin() +
                               static_cast<std::ptrdiff_t>(close));
    return arguments;
}

std::vector<Token> expandMacroTokens(
    const std::vector<Token>& input,
    const std::unordered_map<std::string, MacroDefinition>& macros,
    unsigned depth = 0) {
    if (depth > 64) {
        const Token& at = input.empty() ? Token{TokenKind::End, "", 1, 1}
                                        : input.front();
        throw SourceError("macro expansion exceeded 64 nested expansions",
                          at.line, at.column);
    }
    std::vector<Token> output;
    for (std::size_t i = 0;
         i < input.size() && input[i].kind != TokenKind::End;) {
        if (input[i].kind != TokenKind::Identifier ||
            i + 2 >= input.size() || !isMacroSymbol(input[i + 1], "!") ||
            !isMacroSymbol(input[i + 2], "(")) {
            output.push_back(input[i++]);
            continue;
        }
        const auto found = macros.find(input[i].text);
        if (found == macros.end()) {
            throw SourceError("unknown macro '" + input[i].text + "'",
                              input[i].line, input[i].column);
        }
        const MacroDefinition& macro = found->second;
        const std::size_t argsClose =
            matchingDelimiter(input, i + 2, "(", ")");
        if (argsClose == input.size()) {
            throw SourceError("unterminated macro invocation",
                              input[i].line, input[i].column);
        }
        const auto arguments = splitMacroArguments(input, i + 2, argsClose);
        std::size_t cursor = argsClose + 1;
        std::vector<std::vector<Token>> blocks;
        for (std::size_t block = 0;
             block < macro.codeblockParameters.size(); ++block) {
            if (cursor >= input.size() ||
                !isMacroSymbol(input[cursor], "{")) {
                throw SourceError("macro '" + macro.name + "' expects " +
                                      std::to_string(
                                          macro.codeblockParameters.size()) +
                                      " caller-supplied codeblock(s)",
                                  input[i].line, input[i].column);
            }
            const std::size_t blockClose =
                matchingDelimiter(input, cursor, "{", "}");
            if (blockClose == input.size()) {
                throw SourceError("unterminated caller-supplied macro codeblock",
                                  input[cursor].line, input[cursor].column);
            }
            blocks.emplace_back(
                input.begin() + static_cast<std::ptrdiff_t>(cursor),
                input.begin() + static_cast<std::ptrdiff_t>(blockClose + 1));
            cursor = blockClose + 1;
        }

        std::vector<Token> substituted;
        for (std::size_t j = 0; j < macro.body.size();) {
            if (isMacroSymbol(macro.body[j], "*") &&
                j + 1 < macro.body.size() &&
                isMacroIdentifier(macro.body[j + 1], "args")) {
                for (std::size_t arg = 0; arg < arguments.size(); ++arg) {
                    if (arg != 0) {
                        substituted.push_back(Token{TokenKind::Symbol, ",",
                                                    input[i].line,
                                                    input[i].column});
                    }
                    substituted.insert(substituted.end(), arguments[arg].begin(),
                                       arguments[arg].end());
                }
                j += 2;
                continue;
            }
            if (isMacroSymbol(macro.body[j], "{") &&
                j + 2 < macro.body.size() &&
                isMacroSymbol(macro.body[j + 1], "{") &&
                macro.body[j + 2].kind == TokenKind::Identifier &&
                j + 3 < macro.body.size() &&
                isMacroSymbol(macro.body[j + 3], "}") &&
                j + 4 < macro.body.size() &&
                isMacroSymbol(macro.body[j + 4], "}")) {
                const auto parameter =
                    std::find(macro.codeblockParameters.begin(),
                              macro.codeblockParameters.end(),
                              macro.body[j + 2].text);
                if (parameter != macro.codeblockParameters.end()) {
                    const std::size_t block = static_cast<std::size_t>(
                        parameter - macro.codeblockParameters.begin());
                    substituted.insert(substituted.end(), blocks[block].begin(),
                                       blocks[block].end());
                    j += 5;
                    continue;
                }
            }
            Token token = macro.body[j++];
            token.line = input[i].line;
            token.column = input[i].column;
            substituted.push_back(std::move(token));
        }
        auto expanded = expandMacroTokens(substituted, macros, depth + 1);
        output.insert(output.end(), expanded.begin(), expanded.end());
        i = cursor;
    }
    if (!input.empty() && input.back().kind == TokenKind::End) {
        output.push_back(input.back());
    }
    return output;
}

std::unordered_map<std::string, MacroDefinition> importedPublicMacros(
    const std::vector<Token>& tokens, const std::string& sourcePath) {
    std::unordered_map<std::string, MacroDefinition> imported;
    const std::filesystem::path source(sourcePath);
    const std::string directory =
        source.has_parent_path() ? source.parent_path().string() : "";
    for (std::size_t i = 0; i + 3 < tokens.size(); ++i) {
        if ((!isMacroIdentifier(tokens[i], "import") &&
             !isMacroIdentifier(tokens[i], "importAs")) ||
             !isMacroSymbol(tokens[i + 1], "(")) {
            continue;
        }
        const std::size_t close =
            matchingDelimiter(tokens, i + 1, "(", ")");
        if (close == tokens.size() || i + 2 >= close ||
            tokens[i + 2].kind != TokenKind::String) {
            continue;
        }
        const std::string requested = tokens[i + 2].text;
        if (requested.size() >= 3 &&
            requested.compare(requested.size() - 3, 3, ".so") == 0) {
            continue;
        }
        const std::filesystem::path relativePath =
            std::filesystem::path(directory) / requested;
        const std::string* embedded =
            embeddedModuleSource(relativePath.string());
        if (embedded == nullptr) {
            embedded = embeddedModuleSource(requested);
        }
        std::string text;
        std::string resolved;
        if (embedded != nullptr) {
            text = *embedded;
            resolved = relativePath.string();
        } else {
            resolved = resolveModulePath(directory, requested);
            if (resolved.empty()) {
                continue;
            }
            std::ifstream input(resolved, std::ios::binary);
            if (!input) {
                continue;
            }
            std::ostringstream sourceText;
            sourceText << input.rdbuf();
            text = sourceText.str();
        }
        Lexer lexer(text, resolved);
        const auto declarations = collectMacroDefinitions(lexer.scan());
        for (const auto& macro : declarations) {
            if (!macro.isPublic) {
                continue;
            }
            if (!imported.emplace(macro.name, macro).second) {
                throw SourceError("duplicate imported macro '" + macro.name +
                                      "'",
                                  tokens[i].line, tokens[i].column);
            }
        }
        i = close;
    }
    return imported;
}

} // namespace

std::string Parser::parseTypeName(const std::string& message) {
    if (!check(TokenKind::Identifier)) {
        fail(message, current());
    }
    std::string type = advance().text;
    while (checkText("|")) {
        // union type: A|B|C
        advance();
        if (!check(TokenKind::Identifier)) {
            fail("expected type name after '|'", current());
        }
        type += "|" + advance().text;
    }
    return type;
}

void Parser::expandMacros() {
    std::vector<bool> removed;
    const auto definitions = collectMacroDefinitions(tokens_, &removed);
    std::unordered_map<std::string, MacroDefinition> macros =
        importedPublicMacros(tokens_, sourcePath_);
    for (const auto& definition : definitions) {
        if (!macros.emplace(definition.name, definition).second) {
            throw SourceError("duplicate macro '" + definition.name + "'",
                              definition.location.line,
                              definition.location.column);
        }
    }

    std::vector<Token> source;
    source.reserve(tokens_.size());
    for (std::size_t i = 0; i < tokens_.size(); ++i) {
        if (!removed[i]) {
            source.push_back(tokens_[i]);
        }
    }
    tokens_ = expandMacroTokens(source, macros);
}

bool Parser::isTypeName(const Token& token) const {
    if (token.kind != TokenKind::Identifier) {
        return false;
    }
    static const std::unordered_set<std::string> scalarTypes = {
        "any", "int", "float", "num", "char", "str", "bool", "numBool",
        "bit", "byte", "int8", "int16", "int32", "int64", "uint8",
        "uint16", "uint32", "uint64", "float32", "float64", "list",
        "tuple", "sentinel", "object", "codeblock", "function",
        "functionAddress",
        "bytes",
        "int32x4", "int64x2", "float32x4", "float64x2", "uint32x4", "uint64x2",
        "bool32x4", "bool64x2"};
    return scalarTypes.count(token.text) != 0 ||
           TypeRegistry::instance().hasNamedType(token.text);
}

std::vector<std::pair<std::string, std::string>> Parser::parseParameters() {
    std::vector<std::pair<std::string, std::string>> parameters;
    if (!checkText(")")) {
        while (true) {
            const std::string type = parseTypeName("expected parameter type");
            const Token name =
                expect(TokenKind::Identifier, "expected parameter name");
            parameters.emplace_back(type, name.text);
            if (!match(",")) {
                break;
            }
        }
    }
    expectText(")", "expected ')' after parameters");
    return parameters;
}

std::vector<Parameter> Parser::parseFunctionParameters() {
    std::vector<Parameter> parameters;
    std::unordered_set<std::string> names;
    bool sawDefault = false;
    if (!checkText(")")) {
        while (true) {
            std::string type = "any";
            bool infersGenericType = false;
            if (matchKeyword("type")) {
                const Token genericType =
                    expect(TokenKind::Identifier, "expected generic type name");
                const bool alreadyGeneric =
                    genericTypeNames_.count(genericType.text) != 0;
                if (!alreadyGeneric && isTypeName(genericType)) {
                    fail("generic type name '" + genericType.text +
                             "' conflicts with an existing type",
                         genericType);
                }
                if (!matchKeyword("of")) {
                    fail("expected 'of' after generic type name", current());
                }
                type = genericType.text;
                genericTypeNames_.insert(type);
                infersGenericType = true;
            } else if (isTypeName(current()) &&
                       peekAt(1).kind == TokenKind::Identifier) {
                type = advance().text;
            }
            const Token name =
                expect(TokenKind::Identifier, "expected parameter name");
            if (!names.insert(name.text).second) {
                fail("duplicate parameter name '" + name.text + "'", name);
            }
            ExpressionPtr defaultValue;
            if (match("=")) {
                if (infersGenericType) {
                    fail("a generic type parameter cannot have a default value",
                         name);
                }
                sawDefault = true;
                defaultValue = parseExpression();
            } else if (sawDefault) {
                fail("required parameters cannot follow a parameter with a default value",
                     name);
            }
            parameters.push_back(
                {std::move(type), name.text, std::move(defaultValue),
                 infersGenericType});
            if (!match(",")) {
                break;
            }
            if (checkText(")")) {
                fail("expected parameter after ','", current());
            }
        }
    }
    expectText(")", "expected ')' after parameters");
    return parameters;
}

bool Parser::looksLikeCodeblockSignature() const {
    if (!checkText("{")) {
        return false;
    }
    int depth = 0;
    for (std::size_t cursor = index_; cursor < tokens_.size(); ++cursor) {
        if (tokens_[cursor].text == "{") {
            ++depth;
        } else if (tokens_[cursor].text == "}") {
            --depth;
            if (depth == 0) {
                return cursor + 1 < tokens_.size() &&
                       tokens_[cursor + 1].text == "{";
            }
        }
    }
    return false;
}

std::vector<std::string> Parser::parseCodeblockSignature() {
    expectText("{", "expected '{' before codeblock parameters");
    std::vector<std::string> names;
    while (!checkText("}")) {
        names.push_back(
            expect(TokenKind::Identifier, "expected codeblock parameter name")
                .text);
        if (!match(",")) {
            break;
        }
        if (checkText("}")) {
            fail("expected codeblock parameter after ','", current());
        }
    }
    expectText("}", "expected '}' after codeblock parameters");
    return names;
}

Function Parser::parseFunction(const std::string& kind, bool topLevel) {
    const Token keyword = expectText(kind, "expected function declaration");
    const Token name = expect(TokenKind::Identifier, "expected function name");
    if (emitDeprecationWarnings_ &&
        (kind == "global" || kind == "func")) {
        warn("'" + kind + "' function declarations are deprecated; use 'fn'",
             keyword);
    }
    expectText("(", "expected '(' after function name");
    Function function;
    function.name = name.text;
    function.sourceLine = name.line;
    function.sourceColumn = name.column;
    function.isGlobal = kind == "global" || (kind == "fn" && topLevel);
    function.isFileFunction = kind == "func";
    const auto outerGenericTypes = genericTypeNames_;
    function.parameters = parseFunctionParameters();
    if ((name.text == "setup" || name.text == "main") &&
        std::any_of(function.parameters.begin(), function.parameters.end(),
                    [](const Parameter& parameter) {
                        return parameter.infersGenericType;
                    })) {
        fail("entry-point functions cannot use generic type parameters", name);
    }
    if (match("-")) {
        expectText(">", "expected '>' after '-' in return type");
        function.returnType = parseTypeName("expected return type after '->'");
    } else if (match(":")) {
        function.returnType = parseTypeName("expected return type after ':'");
    }
    while (looksLikeCodeblockSignature()) {
        std::vector<std::string> names = parseCodeblockSignature();
        for (const std::string& blockName : names) {
            if (std::find(function.codeblockParameters.begin(),
                          function.codeblockParameters.end(),
                          blockName) != function.codeblockParameters.end()) {
                fail("duplicate codeblock parameter '" + blockName + "'", name);
            }
            if (!codeblockNames_.insert(blockName).second) {
                fail("duplicate codeblock name '" + blockName + "'", name);
            }
            if (std::find_if(function.parameters.begin(),
                             function.parameters.end(),
                             [&](const Parameter& parameter) {
                                 return parameter.name == blockName;
                             }) != function.parameters.end()) {
                fail("duplicate function parameter/codeblock name '" + blockName +
                         "'",
                     name);
            }
            function.codeblockParameters.push_back(blockName);
        }
    }
    if ((name.text == "setup" || name.text == "main") &&
        !function.codeblockParameters.empty()) {
        fail("entry-point functions cannot declare codeblock parameters", name);
    }
    // Generic constraints: where T:number, U:integer
    if (current().kind == TokenKind::Identifier && current().text == "where") {
        advance();
        do {
            const Token typeNameTok = expect(TokenKind::Identifier, "expected generic type name in where constraint");
            if (match(":")) {
                // ok
            } else if (current().kind == TokenKind::Identifier && current().text == "is") {
                advance();
            } else {
                fail("expected ':' or 'is' in generic constraint", current());
            }
            const Token constraintTok = expect(TokenKind::Identifier, "expected generic constraint name");
            GenericConstraint gc;
            gc.typeName = typeNameTok.text;
            gc.constraint = constraintTok.text;
            function.genericConstraints.push_back(std::move(gc));
        } while (match(","));
    }
    // Function contracts: require(<bool expr>[, ...]) / ensure(<bool expr>[, ...])
    // Multiple conditions are allowed; all must be true.
    while (current().kind == TokenKind::Identifier &&
           (current().text == "require" || current().text == "ensure")) {
        const Token clause = advance();
        expectText("(", "expected '(' after '" + clause.text + "'");
        do {
            ExpressionPtr expr = parseExpression();
            ContractClause cc;
            cc.expression = std::move(expr);
            cc.line = clause.line;
            cc.column = clause.column;
            if (clause.text == "require") function.preconditions.push_back(std::move(cc));
            else function.ensures.push_back(std::move(cc));
        } while (match(","));
        expectText(")", "expected ')' after " + clause.text + " condition");
    }
    const std::string savedConstructorParent = currentConstructorParent_;
    currentConstructorParent_.clear();
    functionStack_.push_back(&function);
    function.statements = parseBlock("function body");
    functionStack_.pop_back();
    currentConstructorParent_ = savedConstructorParent;
    genericTypeNames_ = outerGenericTypes;
    (void)keyword;
    (void)topLevel;
    return function;
}

Function Parser::parseExport() {
    expectText("export", "expected export declaration");
    const Token signatureToken = expect(
        TokenKind::String,
        "expected a quoted C signature string after 'export'");
    const Token name =
        expect(TokenKind::Identifier, "expected exported function name");
    if (name.text == "setup" || name.text == "main") {
        fail("cannot export entry-point function '" + name.text + "'", name);
    }
    expectText("(", "expected '(' after exported function name");
    Function function;
    function.name = name.text;
    function.sourceLine = name.line;
    function.sourceColumn = name.column;
    function.isGlobal = true;
    function.isFileFunction = false;
    function.parameters = parseFunctionParameters();
    if (std::any_of(function.parameters.begin(), function.parameters.end(),
                    [](const Parameter& parameter) {
                        return parameter.infersGenericType;
                    })) {
        fail("exported functions cannot use generic type parameters", name);
    }
    if (match("-")) {
        expectText(">", "expected '>' after '-' in return type");
        function.returnType = parseTypeName("expected return type after '->'");
    } else if (match(":")) {
        function.returnType = parseTypeName("expected return type after ':'");
    }
    if (looksLikeCodeblockSignature()) {
        fail("exported functions cannot declare codeblock parameters", name);
    }

    ExportSignature signature;
    std::string error;
    if (!parseExportSignature(signatureToken.text, signature, error)) {
        fail(error, signatureToken);
    }
    if (!checkExportCompatibility(function, signature, error)) {
        fail(error, name);
    }
    exports_.push_back(
        {function.name, signatureToken.text, name.line, name.column});
    functionStack_.push_back(&function);
    function.statements = parseBlock("function body");
    functionStack_.pop_back();
    return function;
}

StatementPtr Parser::parseLocalFunction() {
    return parseScopedFunction("local");
}

StatementPtr Parser::parseLambda() {
    return parseScopedFunction("lambda");
}

StatementPtr Parser::parseScopedFunction(const std::string& kind) {
    const Token keyword = expectText(kind, "expected '" + kind + "' function");
    if (emitDeprecationWarnings_ && kind == "local") {
        warn("'local' function declarations are deprecated; use 'fn'",
             keyword);
    }
    const Token name = expect(TokenKind::Identifier, "expected function name");
    expectText("(", "expected '(' after function name");
    auto function = std::make_shared<Function>();
    function->name = name.text;
    function->sourceLine = name.line;
    function->sourceColumn = name.column;
    function->isLambda = kind == "lambda";
    const auto outerGenericTypes = genericTypeNames_;
    function->parameters = parseFunctionParameters();
    if (match("-")) {
        expectText(">", "expected '>' after '-' in return type");
        function->returnType = parseTypeName("expected return type");
    } else if (match(":")) {
        function->returnType = parseTypeName("expected return type");
    }
    while (looksLikeCodeblockSignature()) {
        std::vector<std::string> names = parseCodeblockSignature();
        for (const std::string& blockName : names) {
            if (std::find(function->codeblockParameters.begin(),
                          function->codeblockParameters.end(),
                          blockName) != function->codeblockParameters.end()) {
                fail("duplicate codeblock parameter '" + blockName + "'", name);
            }
            if (!codeblockNames_.insert(blockName).second) {
                fail("duplicate codeblock name '" + blockName + "'", name);
            }
            if (std::find_if(function->parameters.begin(),
                             function->parameters.end(),
                             [&](const Parameter& parameter) {
                                 return parameter.name == blockName;
                             }) != function->parameters.end()) {
                fail("duplicate function parameter/codeblock name '" + blockName +
                         "'",
                     name);
            }
            function->codeblockParameters.push_back(blockName);
        }
    }
    const std::string savedConstructorParent = currentConstructorParent_;
    currentConstructorParent_.clear();
    functionStack_.push_back(function.get());
    function->statements = parseBlock(kind + " function body");
    functionStack_.pop_back();
    currentConstructorParent_ = savedConstructorParent;
    genericTypeNames_ = outerGenericTypes;
    (void)keyword;
    registerNestedFunction(function);
    return std::make_unique<FunctionDeclarationStatement>(std::move(function));
}

void Parser::registerNestedFunction(
    const std::shared_ptr<Function>& function) {
    if (!functionStack_.empty()) {
        functionStack_.back()->nestedFunctions.push_back(function);
    }
}

void Parser::parseStructDefinition() {
    const Token start = expectText("struct", "expected 'struct'");
    const Token name = expect(TokenKind::Identifier, "expected struct name");
    if (TypeRegistry::instance().hasNamedType(name.text)) {
        fail("duplicate named type '" + name.text + "'", name);
    }
    StructDef definition;
    definition.name = name.text;
    std::vector<std::string> pushedGenerics;
    if (match("(")) {
        while (!checkText(")")) {
            expectText("type", "expected 'type' in struct generic parameter");
            const Token genericType = expect(TokenKind::Identifier, "expected generic type name");
            expectText("of", "expected 'of' after generic type name");
            const Token bindsField = expect(TokenKind::Identifier, "expected field name to bind generic type");
            definition.genericParams.push_back({genericType.text, bindsField.text});
            if (genericTypeNames_.insert(genericType.text).second) pushedGenerics.push_back(genericType.text);
            if (!match(",")) break;
        }
        expectText(")", "expected ')' after struct generic parameters");
    }
    expectText("{", "expected '{' before struct body");
    while (!checkText("}")) {
        if ((checkText("local") || checkText("fn")) &&
            peekAt(1).kind == TokenKind::Identifier &&
            peekAt(2).text == "(") {
            const Token methodKeyword = advance();
            if (emitDeprecationWarnings_ && methodKeyword.text == "local") {
                warn("'local' function declarations are deprecated; use 'fn'",
                     methodKeyword);
            }
            const Token method =
                expect(TokenKind::Identifier, "expected method name");
            expectText("(", "expected '(' after method name");
            ClassMethod classMethod;
            classMethod.name = method.text;
            classMethod.sourceLine = method.line;
            classMethod.sourceColumn = method.column;
            classMethod.params = parseParameters();
            if (match("-")) {
                expectText(">", "expected '>' after '-' in return type");
                classMethod.returnType = parseTypeName("expected return type after '->'");
            } else if (match(":")) {
                classMethod.returnType = parseTypeName("expected return type after ':'");
            }
            const std::string savedConstructorParent = currentConstructorParent_;
            currentConstructorParent_.clear();
            classMethod.body = parseBlock("method body");
            currentConstructorParent_ = savedConstructorParent;
            definition.methods.push_back(std::move(classMethod));
            continue;
        }
        const std::string type = parseTypeName("expected struct field type");
        const Token field =
            expect(TokenKind::Identifier, "expected struct field name");
        expectText(";", "expected ';' after struct field");
        definition.fields.push_back({type, field.text, false});
    }
    expectText("}", "expected '}' after struct definition");
    for (const auto& g : pushedGenerics) genericTypeNames_.erase(g);
    TypeRegistry::instance().addStruct(std::move(definition));
    (void)start;
}

void Parser::parseClassDefinition() {
    const Token keyword = expectText("class", "expected 'class'");
    if (emitDeprecationWarnings_) {
        warn("'class' declarations are deprecated; use 'template'", keyword);
    }
    parseClassOrTemplate(false);
}

void Parser::parseTemplateDefinition() {
    expectText("template", "expected 'template'");
    parseClassOrTemplate(true);
}

void Parser::parseClassOrTemplate(bool isTemplate) {
    const Token name = expect(TokenKind::Identifier,
                              isTemplate ? "expected template name"
                                         : "expected class name");
    if (TypeRegistry::instance().hasNamedType(name.text)) {
        fail("duplicate named type '" + name.text + "'", name);
    }
    ClassDef definition;
    definition.name = name.text;
    definition.isTemplate = isTemplate;

    std::unordered_set<std::string> parameterNames;
    if (isTemplate) {
        expectText("(", "expected '(' after template name");
        definition.constructorParams = parseParameters();
        for (const auto& parameter : definition.constructorParams) {
            if (!parameterNames.insert(parameter.second).second) {
                fail("duplicate template parameter '" + parameter.second + "'",
                     name);
            }
        }
    }

    const char* inheritanceKeyword = isTemplate ? "extending" : "extends";
    if (matchKeyword(inheritanceKeyword)) {
        const Token parentName = expect(
            TokenKind::Identifier,
            isTemplate ? "expected parent template name after 'extending'"
                       : "expected parent class name after 'extends'");
        const ClassDef* parent =
            TypeRegistry::instance().findClass(parentName.text);
        if (parent == nullptr) {
            fail(std::string("unknown parent ") +
                     (isTemplate ? "template" : "class") + " '" +
                     parentName.text + "' (declare it before '" + name.text +
                     "')",
                 parentName);
        }
        if (parent->isTemplate != isTemplate) {
            fail(std::string(isTemplate ? "template" : "class") + " '" +
                     name.text + "' cannot extend " +
                     (parent->isTemplate ? "template" : "class") + " '" +
                     parentName.text + "'; use '" +
                     (parent->isTemplate ? "template" : "class") +
                     "' instead",
                 parentName);
        }
        definition.parent = parentName.text;
    }

    expectText("{", isTemplate ? "expected '{' before template body"
                               : "expected '{' before class body");
    while (!checkText("}")) {
        if ((checkText("local") || checkText("fn")) &&
            peekAt(1).kind == TokenKind::Identifier &&
            peekAt(2).text == "(") {
            const Token methodKeyword = advance();
            if (emitDeprecationWarnings_ && methodKeyword.text == "local") {
                warn("'local' function declarations are deprecated; use 'fn'",
                     methodKeyword);
            }
            const Token method =
                expect(TokenKind::Identifier, "expected method name");
            if (isTemplate && method.text == "init") {
                fail("a template declares its constructor parameters in its "
                     "header; 'init' methods are not allowed",
                     method);
            }
            expectText("(", "expected '(' after method name");
            ClassMethod classMethod;
            classMethod.name = method.text;
            classMethod.sourceLine = method.line;
            classMethod.sourceColumn = method.column;
            classMethod.params = parseParameters();
            if (match("-")) {
                expectText(">", "expected '>' after '-' in return type");
                classMethod.returnType = parseTypeName("expected return type after '->'");
            } else if (match(":")) {
                classMethod.returnType = parseTypeName("expected return type after ':'");
            }
            const std::string savedConstructorParent =
                currentConstructorParent_;
            currentConstructorParent_ = method.text == "init"
                                            ? definition.parent
                                            : std::string{};
            classMethod.body = parseBlock("method body");
            currentConstructorParent_ = savedConstructorParent;
            definition.methods.push_back(std::move(classMethod));
            continue;
        }
        bool constant = false;
        if (checkText("const")) {
            constant = true;
            advance();
        }
        const std::string type = parseTypeName(
            isTemplate ? "expected template field type"
                       : "expected class field type");
        const Token field =
            expect(TokenKind::Identifier,
                   isTemplate ? "expected template field name"
                              : "expected class field name");
        if (isTemplate && parameterNames.count(field.text) != 0) {
            fail("template parameter '" + field.text +
                     "' is already a field; remove the duplicate declaration",
                 field);
        }
        ExpressionPtr initializer;
        if (match("=")) {
            initializer = parseExpression();
        }
        expectText(";", isTemplate ? "expected ';' after template field"
                                   : "expected ';' after class field");
        definition.fields.push_back(
            {type, field.text, constant, std::move(initializer)});
    }
    expectText("}", isTemplate ? "expected '}' after template definition"
                               : "expected '}' after class definition");

    if (isTemplate) {
        // Header parameters become fields, so methods can read `this.<name>`
        // and construction can bind each argument by name.
        std::vector<ClassFieldDef> fields;
        fields.reserve(definition.constructorParams.size() +
                       definition.fields.size());
        for (const auto& parameter : definition.constructorParams) {
            fields.push_back(
                {parameter.first, parameter.second, false, nullptr});
        }
        for (ClassFieldDef& field : definition.fields) {
            fields.push_back(std::move(field));
        }
        definition.fields = std::move(fields);
    }

    TypeRegistry::instance().addClass(std::move(definition));
}

void Parser::parseEnumDefinition() {
    expectText("enum", "expected 'enum'");
    const Token name = expect(TokenKind::Identifier, "expected enum name");
    if (TypeRegistry::instance().hasNamedType(name.text)) {
        fail("duplicate named type '" + name.text + "'", name);
    }
    EnumDef definition;
    definition.name = name.text;
    std::vector<std::string> pushedGenerics;
    if (match("(")) {
        while (!checkText(")")) {
            expectText("type", "expected 'type' in enum generic parameter");
            const Token genericType = expect(TokenKind::Identifier, "expected generic type name");
            expectText("of", "expected 'of' after generic type name");
            const Token bindsField = expect(TokenKind::Identifier, "expected field name to bind generic type");
            definition.genericParams.push_back({genericType.text, bindsField.text});
            if (genericTypeNames_.insert(genericType.text).second) pushedGenerics.push_back(genericType.text);
            if (!match(",")) break;
        }
        expectText(")", "expected ')' after enum generic parameters");
    }
    expectText("=", "expected '=' after enum name");
    expectText("[", "expected '[' before enum variants");
    while (!checkText("]")) {
        const Token variantName =
            expect(TokenKind::Identifier, "expected enum variant name");
        EnumVariant variant;
        variant.name = variantName.text;
        if (match("(")) {
            if (!checkText(")")) {
                while (true) {
                    const std::string type =
                        parseTypeName("expected enum payload type");
                    const Token field = expect(
                        TokenKind::Identifier, "expected enum payload name");
                    variant.fields.push_back({type, field.text, false});
                    if (!match(",")) {
                        break;
                    }
                }
            }
            expectText(")", "expected ')' after enum payload");
        }
        definition.variants.push_back(std::move(variant));
        if (!match(",")) {
            break;
        }
    }
    expectText("]", "expected ']' after enum variants");
    expectText("{", "expected '{' after enum variants");
    int depth = 1;
    while (depth > 0) {
        if (check(TokenKind::End)) {
            fail("unterminated enum body", current());
        }
        if (checkText("{")) {
            ++depth;
        } else if (checkText("}")) {
            --depth;
        }
        advance();
    }
    for (const auto& g : pushedGenerics) genericTypeNames_.erase(g);
    TypeRegistry::instance().addEnum(std::move(definition));
}

std::unordered_map<std::string, Function> Parser::parseProgram(
    bool requireEntryPoints, bool resetTypeRegistry,
    bool emitDeprecationWarnings) {
    emitDeprecationWarnings_ = emitDeprecationWarnings;
    expandMacros();
    if (resetTypeRegistry) {
        TypeRegistry::reset();
    }
    std::unordered_map<std::string, Function> functions;
    while (!check(TokenKind::End)) {
        if (checkText("export")) {
            const Token name = peekAt(2);
            Function function = parseExport();
            if (functions.find(function.name) != functions.end()) {
                fail("duplicate function '" + function.name + "'", name);
            }
            programOrder_.push_back(function.name);
            functions.emplace(function.name, std::move(function));
            continue;
        }
        if (checkText("struct")) {
            parseStructDefinition();
            continue;
        }
        if (checkText("template") &&
            peekAt(1).kind == TokenKind::Identifier) {
            parseTemplateDefinition();
            continue;
        }
        if (checkText("class")) {
            parseClassDefinition();
            continue;
        }
        if (checkText("enum")) {
            parseEnumDefinition();
            continue;
        }
        if (checkText("fn") || checkText("func") || checkText("global")) {
            const std::string kind = current().text;
            const Token name = peekAt(1);
            Function function = parseFunction(kind, true);
            if (functions.find(function.name) != functions.end()) {
                fail("duplicate function '" + function.name + "'", name);
            }
            programOrder_.push_back(function.name);
            functions.emplace(function.name, std::move(function));
            continue;
        }
        fail("expected top-level function declaration", current());
    }
    if (requireEntryPoints) {
        if (functions.find("setup") == functions.end()) {
            warn("setup() is optional; no setup() function was declared",
                 current());
        }
        if (functions.find("main") == functions.end()) {
            fail("program must define fn main()", current());
        }
    }
    return functions;
}

StatementPtr Parser::parseStatement() {
    if (checkKeyword("type") && peekAt(1).kind == TokenKind::Identifier && peekAt(2).text == "=") {
        const Token keyword = advance(); // type
        const Token name = expect(TokenKind::Identifier, "expected type alias name");
        expectText("=", "expected '=' in type alias");
        const std::string target = parseTypeName("expected target type in type alias");
        expectText(";", "expected ';' after type alias");
        if (!functionStack_.empty() && functionStack_.back()->name != "setup") {
            fail("type aliases must be declared in fn setup()", keyword);
        }
        if (TypeRegistry::instance().hasNamedType(name.text)) {
            fail("type alias '" + name.text + "' conflicts with an existing type", name);
        }
        TypeRegistry::instance().addTypeAlias(name.text, target);
        return std::make_unique<ExpressionStatement>(
            std::make_unique<LiteralExpression>(Value{std::int64_t{0}}));
    }
    if (checkText("build") && peekAt(1).kind == TokenKind::Identifier) {
        advance();
        const Token type =
            expect(TokenKind::Identifier, "expected template name after 'build'");
        const ClassDef* definition =
            TypeRegistry::instance().findClass(type.text);
        if (definition == nullptr) {
            if (TypeRegistry::instance().findStruct(type.text) != nullptr ||
                TypeRegistry::instance().findEnum(type.text) != nullptr) {
                fail("'build' requires a template; '" + type.text +
                         "' is not a template",
                     type);
            }
            fail("unknown template '" + type.text + "'", type);
        }
        if (!definition->isTemplate) {
            fail("'build' requires a template; '" + type.text +
                     "' is not a template",
                 type);
        }
        expectText("(", "expected '(' after template name");
        std::vector<ExpressionPtr> arguments = parseArguments();
        if (!matchKeyword("named")) {
            fail("expected 'named' after build arguments", current());
        }
        const Token variable =
            expect(TokenKind::Identifier, "expected variable name after 'named'");
        expectText(";", "expected ';' after build statement");
        return std::make_unique<DeclarationStatement>(
            type.text, variable.text,
            std::make_unique<NewExpression>(type.text, std::move(arguments),
                                            type.line, type.column),
            type.line, type.column);
    }
    if (checkText("super") && peekAt(1).text == "(") {
        const Token keyword = advance();
        if (currentConstructorParent_.empty()) {
            fail("super(...) is only valid inside an init() constructor of a class that extends another class",
                 keyword);
        }
        expectText("(", "expected '(' after 'super'");
        std::vector<ExpressionPtr> arguments = parseArguments();
        expectText(";", "expected ';' after super constructor call");
        return std::make_unique<SuperConstructorStatement>(
            currentConstructorParent_, std::move(arguments), keyword.line,
            keyword.column);
    }
    if (checkText("import")) {
        return parseImport();
    }
    if (checkText("importAs")) {
        return parseImportAs();
    }
    if (checkText("importAll")) {
        return parseImportAll();
    }
    if (checkText("local") && peekAt(1).kind == TokenKind::Identifier &&
        peekAt(2).text == "(") {
        return parseLocalFunction();
    }
    if (checkText("fn") && peekAt(1).kind == TokenKind::Identifier &&
        peekAt(2).text == "(") {
        Function function = parseFunction("fn", false);
        auto owned = std::make_shared<Function>(std::move(function));
        registerNestedFunction(owned);
        return std::make_unique<FunctionDeclarationStatement>(std::move(owned));
    }
    if (checkText("lambda") && peekAt(1).kind == TokenKind::Identifier &&
        peekAt(2).text == "(") {
        return parseLambda();
    }
    if (checkText("async") && peekAt(1).kind == TokenKind::Identifier &&
        peekAt(2).text == "(") {
        Function function = parseFunction("async", false);
        auto owned = std::make_shared<Function>(std::move(function));
        registerNestedFunction(owned);
        return std::make_unique<FunctionDeclarationStatement>(
            std::move(owned));
    }

    if (checkText("func")) {
        fail("file-wide func declarations are only allowed at top level",
             current());
    }
    if (checkText("global") && peekAt(1).kind == TokenKind::Identifier &&
        peekAt(2).text == "(") {
        Function function = parseFunction("global", false);
        auto owned = std::make_shared<Function>(std::move(function));
        registerNestedFunction(owned);
        return std::make_unique<FunctionDeclarationStatement>(std::move(owned));
    }
    if (checkText("return")) {
        return parseReturn();
    }
    if (checkText("switch")) {
        return parseSwitch();
    }
    if (checkText("try")) {
        return parseTryCatch();
    }
    if (checkText("exec")) {
        return parseExec();
    }
    if (checkText("if")) {
        return parseIf();
    }
    if (checkText("while")) {
        return parseWhile();
    }
    if (checkText("for")) {
        return parseFor();
    }
    if (checkText("doWhile")) {
        return parseDoWhile();
    }
    if (checkText("iterate")) {
        return parseIterate();
    }
    if (checkText("forever")) {
        return parseForever();
    }
    if (checkText("break") || checkText("continue") ||
        checkText("restart")) {
        return parseLoopControl();
    }
    if (checkText("await")) {
        return parseCallStatement();
    }
    bool dottedCall = false;
    if (check(TokenKind::Identifier) && peekAt(1).text == ".") {
        std::size_t offset = 1;
        while (peekAt(offset).text == "." &&
               peekAt(offset + 1).kind == TokenKind::Identifier) {
            offset += 2;
        }
        dottedCall = peekAt(offset).text == "(";
    }
    if ((check(TokenKind::Identifier) &&
         (peekAt(1).text == "(" || dottedCall)) ||
        (checkText("global") && peekAt(1).text == ".")) {
        return parseCallStatement();
    }
    return parseSimpleStatement(true);
}

StatementPtr Parser::parseImport() {
    const Token keyword = expectText("import", "expected 'import'");
    expectText("(", "expected '(' after import");
    const Token path = expect(TokenKind::String, "expected module path string");
    expectText(")", "expected ')' after module path");
    expectText(";", "expected ';' after import");
    imports_.push_back(ImportRecord{path.text, "", keyword.line,
                                    keyword.column});
    return std::make_unique<ImportStatement>(path.text, "", false, keyword.line,
                                              keyword.column);
}

StatementPtr Parser::parseImportAs() {
    const Token keyword = expectText("importAs", "expected 'importAs'");
    expectText("(", "expected '(' after importAs");
    const Token path = expect(TokenKind::String, "expected module path string");
    expectText(",", "expected ',' after module path");
    const Token alias = expect(TokenKind::String, "expected module alias string");
    expectText(")", "expected ')' after importAs arguments");
    expectText(";", "expected ';' after importAs");
    imports_.push_back(ImportRecord{path.text, alias.text, keyword.line,
                                    keyword.column});
    return std::make_unique<ImportStatement>(path.text, alias.text, false,
                                              keyword.line, keyword.column);
}

StatementPtr Parser::parseImportAll() {
    const Token keyword = expectText("importAll", "expected 'importAll'");
    expectText("(", "expected '(' after importAll");
    const Token path = expect(TokenKind::String, "expected module path string");
    expectText(")", "expected ')' after importAll");
    expectText(";", "expected ';' after importAll");
    imports_.push_back(ImportRecord{path.text, "", keyword.line,
                                    keyword.column});
    return std::make_unique<ImportStatement>(path.text, "", true, keyword.line,
                                              keyword.column);
}

StatementPtr Parser::parseCallStatement() {
    ExpressionPtr call = parseExpression();
    auto* callExpression = dynamic_cast<CallExpression*>(call.get());
    auto* methodCallExpression = dynamic_cast<MethodCallExpression*>(call.get());
    bool hadCodeblocks = false;
    auto addCodeblocks = [&](auto* expression) {
        while (checkText("{")) {
            hadCodeblocks = true;
            if (peekAt(1).text == "{") {
                advance();
                advance();
                const std::string name =
                    expect(TokenKind::Identifier,
                           "expected codeblock name inside '{{...}}'")
                        .text;
                expectText("}", "expected '}' after codeblock name");
                expectText("}", "expected '}' after codeblock reference");
                expression->addNamedCodeblock(name);
            } else {
                expression->addInlineCodeblock(parseBlock("codeblock"));
            }
        }
    };
    if (callExpression != nullptr) {
        addCodeblocks(callExpression);
    } else if (methodCallExpression != nullptr) {
        addCodeblocks(methodCallExpression);
    }
    if (checkText(";")) {
        advance();
    } else if (!hadCodeblocks) {
        fail("expected ';' after call", current());
    }
    return std::make_unique<ExpressionStatement>(std::move(call));
}

ExpressionPtr Parser::parseCallExpression() {
    const Token start = advance();
    std::string name = start.text;
    if (name == "global") {
        expectText(".", "expected '.' after 'global'");
        name = expect(TokenKind::Identifier,
                      "expected function name after 'global.'")
                   .text;
        fail("the 'global.' prefix is no longer supported; use '" + name +
                 "' instead",
             start);
    }
    while (match(".")) {
        const Token part =
            expect(TokenKind::Identifier, "expected name after '.'");
        name += "." + part.text;
    }
    expectText("(", "expected '(' after function name");
    std::vector<ExpressionPtr> arguments = parseArguments();
    return std::make_unique<CallExpression>(std::move(name),
                                             std::move(arguments), start.line,
                                             start.column);
}

std::vector<ExpressionPtr> Parser::parseArguments() {
    std::vector<ExpressionPtr> arguments;
    if (!checkText(")")) {
        for (;;) {
            arguments.push_back(parseExpression());
            if (!match(",")) {
                break;
            }
        }
    }
    expectText(")", "expected ')' after arguments");
    return arguments;
}

ExpressionPtr Parser::parseInterpString(const Token& token) {
    auto expression = std::make_unique<InterpStringExpression>();
    const std::string& raw = token.text;
    std::string literal;
    std::size_t index = 0;
    while (index < raw.size()) {
        const char current = raw[index];
        if (current == '\\' && index + 1 < raw.size()) {
            const char escaped = raw[index + 1];
            index += 2;
            switch (escaped) {
            case 'n':
                literal += '\n';
                break;
            case 'r':
                literal += '\r';
                break;
            case 't':
                literal += '\t';
                break;
            case '\\':
                literal += '\\';
                break;
            case '"':
                literal += '"';
                break;
            case 'e':
                literal += '\x1b';
                break;
            case '{':
                literal += '{';
                break;
            case '}':
                literal += '}';
                break;
            default:
                fail("unknown string escape \\" + std::string(1, escaped),
                     token.line, token.column);
            }
            continue;
        }
        if (current == '{') {
            std::size_t cursor = index + 1;
            bool inString = false;
            std::size_t end = std::string::npos;
            while (cursor < raw.size()) {
                const char inner = raw[cursor];
                if (inString) {
                    if (inner == '\\') {
                        cursor += 2;
                        continue;
                    }
                    if (inner == '"') {
                        inString = false;
                    }
                } else if (inner == '"') {
                    inString = true;
                } else if (inner == '}') {
                    end = cursor;
                    break;
                }
                ++cursor;
            }
            if (end == std::string::npos) {
                fail("missing '}' in interpolated string", token.line,
                     token.column);
            }
            const std::string body = raw.substr(index + 1, end - index - 1);
            if (body.find_first_not_of(" \t") == std::string::npos) {
                fail("empty '{}' interpolation", token.line, token.column);
            }
            expression->addLiteral(literal);
            literal.clear();
            try {
                Lexer lexer(body, "");
                Parser parser(lexer.scan());
                ExpressionPtr inner = parser.parseExpression();
                if (!parser.check(TokenKind::End)) {
                    fail("invalid expression in interpolated string",
                         token.line, token.column);
                }
                expression->addExpression(std::move(inner));
            } catch (const SourceError& error) {
                fail(error.what(), token.line, token.column);
            }
            index = end + 1;
            continue;
        }
        if (current == '}') {
            fail("stray '}' in interpolated string", token.line, token.column);
        }
        literal += current;
        ++index;
    }
    expression->addLiteral(literal);
    return expression;
}

StatementPtr Parser::parseReturn() {
    const Token token = expectText("return", "expected 'return'");
    ExpressionPtr value;
    if (!checkText(";")) {
        value = parseExpression();
    }
    expectText(";", "expected ';' after return");
    return std::make_unique<ReturnStatement>(std::move(value), token.line,
                                             token.column);
}

StatementPtr Parser::parseSwitch() {
    const Token start = expectText("switch", "expected 'switch'");
    expectText("(", "expected '(' after 'switch'");
    ExpressionPtr value = parseExpression();
    expectText(")", "expected ')' after switch value");
    expectText("{", "expected '{' before switch cases");
    std::vector<SwitchCase> cases;
    bool sawDefault = false;
    while (!checkText("}")) {
        if (checkText("case")) {
            advance();
            expectText("(", "expected '(' after 'case'");
            ExpressionPtr pattern = parseExpression();
            expectText(")", "expected ')' after case pattern");
            cases.push_back(
                {std::move(pattern), parseBlock("case body")});
            continue;
        }

        if (checkText("default")) {
            if (sawDefault) {
                fail("switch may contain only one default case", current());
            }
            sawDefault = true;
            advance();
            expectText("(", "expected '(' after 'default'");
            expectText(")", "expected ')' after 'default'");
            cases.push_back({nullptr, parseBlock("default body")});
            continue;
        }
        fail("expected 'case' or 'default' in switch", current());
    }
    expectText("}", "expected '}' after switch");
    return std::make_unique<SwitchStatement>(std::move(value),
                                              std::move(cases), start.line,
                                              start.column);
}

StatementPtr Parser::parseTryCatch() {
    const Token start = expectText("try", "expected 'try'");
    StatementList tryStatements = parseBlock("try body");
    std::vector<CatchClause> catches;
    std::unordered_set<std::string> seenErrorCodes;
    bool catchAllSeen = false;
    while (checkText("catch")) {
        const Token catchToken = advance();
        if (catchAllSeen) {
            fail("catch-all clause must be the final catch clause", catchToken);
        }
        CatchClause clause;
        clause.line = catchToken.line;
        clause.column = catchToken.column;
        if (match("(")) {
            const Token selector = expect(
                TokenKind::Identifier, "expected error code or 'str' in catch clause");
            if (selector.text == "str") {
                const Token name =
                    expect(TokenKind::Identifier, "expected catch variable name");
                clause.catchName = name.text;
                clause.line = name.line;
                clause.column = name.column;
                catchAllSeen = true;
            } else {
                // Accept both the named code and its LE### number. Normalising
                // here also makes `catch (LE015)` and `catch (divisionByZero)`
                // count as the same handler for duplicate detection.
                clause.errorCode = namedCodeFor(selector.text);
                if (!seenErrorCodes.insert(clause.errorCode).second) {
                    fail("duplicate catch code '" + clause.errorCode + "'",
                         selector);
                }
            }
            expectText(")", "expected ')' after catch selector");
        } else {
            catchAllSeen = true;
        }
        clause.body = parseBlock("catch body");
        catches.push_back(std::move(clause));
    }

    const bool hasFinally = checkText("finally");
    StatementList finallyStatements;
    if (hasFinally) {
        advance();
        finallyStatements = parseBlock("finally body");
    }
    if (catches.empty() && !hasFinally) {
        fail("try requires at least one catch or finally clause", current());
    }
    return std::make_unique<TryCatchStatement>(
        std::move(tryStatements), std::move(catches), hasFinally,
        std::move(finallyStatements), start.line, start.column);
}

StatementPtr Parser::parseExec() {
    const Token start = expectText("exec", "expected 'exec'");
    expectText("(", "expected '(' after exec");
    std::vector<ExpressionPtr> arguments;
    if (!checkText(")")) {
        while (true) {
            arguments.push_back(parseExpression());
            if (!match(",")) {
                break;
            }
        }
    }
    expectText(")", "expected ')' after exec arguments");
    if (checkText("{") && peekAt(1).text == "{") {
        advance();
        advance();
        const std::string name =
            expect(TokenKind::Identifier, "expected codeblock name").text;
        expectText("}", "expected '}' after codeblock name");
        expectText("}", "expected '}' after codeblock reference");
        if (checkText(";")) {
            advance();
        }
        return std::make_unique<ExecStatement>(
            std::move(arguments), name,
            std::vector<std::pair<std::string, std::string>>{}, StatementList{},
            start.line, start.column);
    }
    StatementList body = parseBlock("codeblock");
    if (checkText(";")) {
        advance();
    }
    return std::make_unique<ExecStatement>(
        std::move(arguments), "", std::vector<std::pair<std::string, std::string>>{},
        std::move(body), start.line, start.column);
}

StatementPtr Parser::parseSimpleStatement(bool requireSemicolon) {
    if (checkText("shared")) {
        return parseSharedDeclaration();
    }
    if (checkText("codeblock")) {
        return parseCodeblockDeclaration();
    }
    if (checkText("const")) {
        advance();
        if (checkText("vargroup") || checkText("dict")) {
            return parseVargroupDeclaration(true);
        }
        return parseDeclaration(true);
    }
    if (checkText("vargroup") || checkText("dict")) {
        return parseVargroupDeclaration(false);
    }
    if (isTypeName(current()) &&
        peekAt(1).kind == TokenKind::Identifier &&
        (peekAt(2).text == "=" || peekAt(2).text == ";" ||
         peekAt(2).text == ".")) {
        if (peekAt(2).text == ".") {
            return parseTypedDotAssignment();
        }
        return parseDeclaration(false);
    }

    if (check(TokenKind::Identifier) && peekAt(1).text == "(") {
        ExpressionPtr call = parseCallExpression();
        if (requireSemicolon) {
            expectText(";", "expected ';' after call");
        }
        return std::make_unique<ExpressionStatement>(std::move(call));
    }

    return parseAssignmentOrExpressionStatement(requireSemicolon);
}

StatementPtr Parser::parseCodeblockDeclaration() {
    const Token keyword = expectText("codeblock", "expected 'codeblock'");
    const Token name = expect(TokenKind::Identifier, "expected codeblock name");
    if (!codeblockNames_.insert(name.text).second) {
        fail("duplicate codeblock name '" + name.text + "'", name);
    }
    expectText("=", "expected '=' in codeblock declaration");
    StatementList body = parseBlock("codeblock");
    std::vector<std::pair<std::string, std::string>> params;
    if (match("[")) {
        while (!checkText("]")) {
            std::string type = "any";
            if (isTypeName(current()) &&
                peekAt(1).kind == TokenKind::Identifier) {
                type = advance().text;
            }
            const Token param = expect(TokenKind::Identifier,
                                       "expected codeblock parameter name");
            params.emplace_back(std::move(type), param.text);
            if (!match(",")) {
                break;
            }
        }
        expectText("]", "expected ']' after codeblock parameters");
    }
    if (checkText(";")) {
        advance();
    }
    return std::make_unique<CodeblockDeclarationStatement>(
        name.text, std::move(params), std::move(body), keyword.line,
        keyword.column);
}

StatementPtr Parser::parseDeclaration(bool constant) {
    const Token type = advance();
    const Token name =
        expect(TokenKind::Identifier, "expected variable name");
    expectText("=", "expected '=' in declaration");
    ExpressionPtr value = parseExpression();
    expectText(";", "expected ';' after declaration");
    if (constant) {
        return std::make_unique<DeclarationStatement>(
            type.text, name.text, std::move(value), type.line, type.column,
            true);
    }
    return std::make_unique<DeclarationStatement>(
        type.text, name.text, std::move(value), type.line, type.column);
}

// `shared <type> name = source;` — the legacy shared-variable declaration. The
// initializer must be a variable name; the aliasing is set up at run time.
StatementPtr Parser::parseSharedDeclaration() {
    const Token keyword = expectText("shared", "expected 'shared'");
    if (!isTypeName(current()) ||
        peekAt(1).kind != TokenKind::Identifier ||
        peekAt(2).text != "=") {
        fail(
            "shared declarations look like 'shared <type> <name> = "
            "<variable>;'",
            keyword);
    }
    const Token type = advance();
    const Token name = expect(TokenKind::Identifier, "expected variable name");
    expectText("=", "expected '=' in shared declaration");
    const Token source = expect(
        TokenKind::Identifier,
        "shared declarations must alias an existing variable name");
    expectText(";", "expected ';' after shared declaration");
    return std::make_unique<SharedDeclarationStatement>(
        type.text, name.text, source.text, type.line, type.column);
}

namespace {

// Builds `a.b.c` as a chain of DotAccessExpression nodes, so a compound
// assignment can read the same field it is about to write.
ExpressionPtr dottedAccess(const std::vector<std::string>& path, int line,
                           int column) {
    ExpressionPtr target =
        std::make_unique<VariableExpression>(path.front(), line, column);
    for (std::size_t index = 1; index < path.size(); ++index) {
        target = std::make_unique<DotAccessExpression>(
            std::move(target), path[index], line, column);
    }
    return target;
}

// The arithmetic operator a compound assignment expands to, or "" when the
// operator is not one of the compound forms.
std::string compoundOperator(const std::string& assignment) {
    if (assignment == "+=") return "+";
    if (assignment == "-=") return "-";
    if (assignment == "*=") return "*";
    if (assignment == "/=") return "/";
    if (assignment == "%=") return "%";
    if (assignment == "**=") return "**";
    if (assignment == "/%=") return "/%";
    return "";
}

} // namespace

StatementPtr Parser::parseTypedDotAssignment() {
    const Token type = advance();
    std::vector<std::string> path{
        expect(TokenKind::Identifier, "expected variable name").text};
    while (match(".")) {
        path.push_back(expect(TokenKind::Identifier,
                              "expected field name after '.'")
                           .text);
    }
    const Token operation = expectAssignmentOperator();
    ExpressionPtr value = parseExpression();
    expectText(";", "expected ';' after assignment");
    if (operation.text != "=") {
        const std::string binaryOperation = compoundOperator(operation.text);
        if (binaryOperation.empty()) {
            fail("unsupported compound assignment operator '" + operation.text +
                     "'",
                 operation.line, operation.column);
        }
        value = std::make_unique<BinaryExpression>(
            binaryOperation, dottedAccess(path, type.line, type.column),
            std::move(value), operation.line, operation.column);
    }
    return std::make_unique<DotAssignmentStatement>(
        std::move(path), type.text, std::move(value), type.line, type.column);
}

StatementPtr Parser::parseVargroupDeclaration(bool constant) {
    Token type = current();
    if (checkText("vargroup")) {
        type = advance();
        warn("'vargroup' is deprecated; use 'dict' instead", type);
    } else {
        type = expectText("dict", "expected 'dict'");
    }
    const Token name = expect(TokenKind::Identifier, "expected variable name");
    expectText("=", "expected '=' in dict declaration");
    ExpressionPtr value = parsePrimary();
    expectText(";", "expected ';' after dict declaration");
    if (constant) {
        return std::make_unique<DeclarationStatement>(
            "dict", name.text, std::move(value), type.line, type.column,
            true);
    }
    return std::make_unique<DeclarationStatement>(
        "dict", name.text, std::move(value), type.line, type.column);
}

StatementPtr Parser::parseAssignmentOrExpressionStatement(bool requireSemicolon) {
    const Token name = expect(
        TokenKind::Identifier,
        "expected a declaration, assignment, or print call");
    if (checkText(".") || checkText("=") || checkText("+=") ||
        checkText("-=") || checkText("*=") || checkText("/=") ||
        checkText("%=") || checkText("**=") || checkText("/%=")) {
        std::vector<std::string> path{name.text};
        while (match(".")) {
            path.push_back(expect(TokenKind::Identifier,
                                  "expected field name after '.'")
                               .text);
        }
        const Token operation = expectAssignmentOperator();
        ExpressionPtr value = parseExpression();
        if (requireSemicolon) {
            expectText(";", "expected ';' after assignment");
        }
        if (operation.text != "=") {
            const std::string binaryOperation = compoundOperator(operation.text);
            if (binaryOperation.empty()) {
                fail("unsupported compound assignment operator '" +
                         operation.text + "'",
                     operation.line, operation.column);
            }
            // Read the field itself, not the leading identifier: `c.v += 1`
            // must compute `c.v + 1`, not `c + 1`.
            value = std::make_unique<BinaryExpression>(
                binaryOperation, dottedAccess(path, name.line, name.column),
                std::move(value), operation.line, operation.column);
        }
        if (path.size() == 1) {
            return std::make_unique<AssignmentStatement>(
                name.text, std::move(value), name.line, name.column);
        }
        return std::make_unique<DotAssignmentStatement>(
            std::move(path), "", std::move(value), name.line, name.column);
    }
    fail("expected assignment or call", current());
}

StatementPtr Parser::parseIf() {
    expectText("if", "expected 'if'");
    expectText("(", "expected '(' after 'if'");
    ExpressionPtr condition = parseExpression();
    expectText(")", "expected ')' after condition");
    StatementList thenStatements = parseBlock("if body");

    std::vector<std::pair<ExpressionPtr, StatementList>> branches;
    while (checkText("elif")) {
        advance();
        expectText("(", "expected '(' after 'elif'");
        ExpressionPtr elifCondition = parseExpression();
        expectText(")", "expected ')' after 'elif' condition");
        branches.emplace_back(std::move(elifCondition),
                              parseBlock("elif body"));
    }
    StatementList elseStatements;
    bool hasElse = false;
    if (checkText("else")) {
        advance();
        hasElse = true;
        if (checkText("if")) {
            elseStatements.push_back(parseIf());
        } else {
            elseStatements = parseBlock("else body");
        }
    }
    StatementList tail = std::move(elseStatements);
    bool tailHasElse = hasElse;
    for (auto branch = branches.rbegin(); branch != branches.rend(); ++branch) {
        StatementList nested;
        nested.push_back(std::make_unique<IfStatement>(
            std::move(branch->first), std::move(branch->second),
            std::move(tail), tailHasElse));
        tail = std::move(nested);
        tailHasElse = true;
    }
    return std::make_unique<IfStatement>(
        std::move(condition), std::move(thenStatements),
        std::move(tail), branches.empty() ? hasElse : true);
}

StatementPtr Parser::parseWhile() {
    expectText("while", "expected 'while'");
    expectText("(", "expected '(' after 'while'");
    ExpressionPtr condition = parseExpression();
    expectText(")", "expected ')' after condition");
    return std::make_unique<WhileStatement>(
        std::move(condition), parseLoopBlock("while body"));
}

StatementPtr Parser::parseFor() {
    expectText("for", "expected 'for'");
    expectText("(", "expected '(' after 'for'");
    // Range form: `for (int i = start (.. | ..=) end [.. step]) { ... }`.
    // Detected by scanning the header for a range operator.
    bool rangeHeader = false;
    int depth = 0;
    for (std::size_t look = index_; look < tokens_.size(); ++look) {
        const Token& token = tokens_[look];
        if (token.kind == TokenKind::End) {
            break;
        }
        if (token.text == "(") {
            ++depth;
            continue;
        }
        if (token.text == ")") {
            if (depth == 0) {
                break;
            }
            --depth;
            continue;
        }
        if (depth == 0 && (token.text == ".." || token.text == "..=")) {
            rangeHeader = true;
            break;
        }
    }
    if (rangeHeader) {
        std::string type = "int";
        if (isTypeName(current()) && peekAt(1).kind == TokenKind::Identifier) {
            type = current().text;
            advance();
        }
        const Token name =
            expect(TokenKind::Identifier, "expected loop variable name");
        expectText("=", "expected '=' in for range");
        ExpressionPtr start = parseExpression();
        bool inclusive = false;
        if (checkText("..")) {
            advance();
        } else if (checkText("..=")) {
            advance();
            inclusive = true;
        } else {
            fail("expected '..' or '..=' in for range", current());
        }
        ExpressionPtr end = parseExpression();
        ExpressionPtr step;
        if (checkText("..")) {
            advance();
            step = parseExpression();
        }
        expectText(")", "expected ')' after for range");
        return std::make_unique<RangeForStatement>(
            type, name.text, std::move(start), std::move(end), inclusive,
            std::move(step), name.line, name.column,
            parseLoopBlock("for body"));
    }
    const Token initStart = current();
    std::string initName;
    if (checkText("int") || checkText("float") || checkText("str") ||
        checkText("bool") || checkText("any") || checkText("list") ||
        checkText("tuple")) {
        if (index_ + 1 < tokens_.size()) {
            initName = tokens_[index_ + 1].text;
        }
    } else if (check(TokenKind::Identifier)) {
        initName = current().text;
    }
    if (initName.empty()) {
        fail("expected for-loop initializer", initStart);
    }
    StatementPtr initializer = parseSimpleStatement(true);
    ExpressionPtr condition = parseExpression();
    StatementPtr update;
    if (checkText(";")) {
        advance();
        if (!checkText(")")) {
            update = parseSimpleStatement(false);
        }
    } else if (!checkText(")")) {
        fail("expected ';' or ')' after for condition", current());
    }
    if (update == nullptr) {
        update = std::make_unique<AssignmentStatement>(
            initName,
            std::make_unique<BinaryExpression>(
                "+",
                std::make_unique<VariableExpression>(
                    initName, initStart.line, initStart.column),
                std::make_unique<LiteralExpression>(
                    static_cast<std::int64_t>(1)),
                initStart.line, initStart.column),
            initStart.line, initStart.column);
    }
    expectText(")", "expected ')' after for clauses");
    return std::make_unique<ForStatement>(
        std::move(initializer), std::move(condition), std::move(update),
        parseLoopBlock("for body"));
}

StatementPtr Parser::parseDoWhile() {
    const Token loop = expectText("doWhile", "expected 'doWhile'");
    expectText("(", "expected '(' after 'doWhile'");
    ExpressionPtr condition;
    if (!checkText(")")) {
        condition = parseExpression();
    }
    expectText(")", "expected ')' after doWhile condition");
    return std::make_unique<DoWhileStatement>(
        std::move(condition), parseLoopBlock("doWhile body"));
}

StatementPtr Parser::parseIterate() {
    const Token loop = expectText("iterate", "expected 'iterate'");
    expectText("(", "expected '(' after 'iterate'");
    ExpressionPtr count = parseExpression();
    expectText(")", "expected ')' after iterate count");
    return std::make_unique<IterateStatement>(
        std::move(count), parseLoopBlock("iterate body"), loop.line,
        loop.column);
}

StatementPtr Parser::parseForever() {
    const Token loop = expectText("forever", "expected 'forever'");
    expectText("(", "expected '(' after 'forever'");
    expectText(")", "forever() does not accept arguments");
    return std::make_unique<ForeverStatement>(
        parseLoopBlock("forever body"), loop.line, loop.column);
}

StatementPtr Parser::parseLoopControl() {
    const Token control = advance();
    if (loopDepth_ == 0) {
        fail("'" + control.text + "' is only valid inside a loop", control);
    }
    expectText(";", "expected ';' after '" + control.text + "'");
    const LoopControlKind kind =
        control.text == "break" ? LoopControlKind::Break
                                 : LoopControlKind::Continue;
    return std::make_unique<LoopControlStatement>(kind);
}

Token Parser::expectAssignmentOperator() {
    if (checkText("=") || checkText("+=") || checkText("-=") ||
        checkText("*=") || checkText("/=") || checkText("%=") ||
        checkText("**=") || checkText("/%=")) {
        return advance();
    }
    fail("expected assignment operator", current());
}

StatementList Parser::parseBlock(const std::string& description) {
    expectText("{", "expected '{' before " + description);
    StatementList statements;
    while (!checkText("}")) {
        if (check(TokenKind::End)) {
            fail("unterminated " + description, current());
        }
        const Token start = current();
        StatementPtr statement = parseStatement();
        statement->setSourceLocation(start.line, start.column);
        statement->setSourcePath(sourcePath_);
        statements.push_back(std::move(statement));
    }
    expectText("}", "expected '}' after " + description);
    return statements;
}

StatementList Parser::parseLoopBlock(const std::string& description) {
    ++loopDepth_;
    StatementList statements = parseBlock(description);
    --loopDepth_;
    return statements;
}

ExpressionPtr Parser::parseExpression() { return parseOrExpr(); }

// or / nor  (lowest precedence). The symbolic || and !|| are the deprecated
// spellings; the operator is stored as written so the runtime can warn.
ExpressionPtr Parser::parseOrExpr() {
    ExpressionPtr expression = parseXorExpr();
    while (matchKeyword("or") || matchKeyword("nor") || match("||") ||
           match("!||")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseXorExpr(),
            operation.line, operation.column);
    }
    return expression;
}

// Logical xor / xnor. These are new operations with no symbolic predecessor,
// so they sit on their own level between `or` and `and`.
ExpressionPtr Parser::parseXorExpr() {
    ExpressionPtr expression = parseAndExpr();
    while (matchKeyword("xor") || matchKeyword("xnor")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseAndExpr(),
            operation.line, operation.column);
    }
    return expression;
}

// and / nand
ExpressionPtr Parser::parseAndExpr() {
    ExpressionPtr expression = parseNotExpr();
    while (matchKeyword("and") || matchKeyword("nand") || match("&&") ||
           match("!&&")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseNotExpr(),
            operation.line, operation.column);
    }
    return expression;
}

// unary logical NOT: the 'not' keyword; '!!' is the deprecated spelling.
ExpressionPtr Parser::parseNotExpr() {
    if (matchKeyword("not") || match("!!")) {
        const Token operation = previous();
        return std::make_unique<UnaryExpression>(
            operation.text, parseNotExpr(), operation.line, operation.column);
    }
    return parseCompExpr();
}

// Equality ('is' / 'isnt'; '==', '!=' and 'not is' are deprecated), then the
// ordering comparisons, which keep their symbolic spelling.
ExpressionPtr Parser::parseCompExpr() {
    ExpressionPtr expression = parseBitwiseOr();
    if (checkKeyword("not") && peekAt(1).text == "is") {
        const Token operation = advance();  // 'not'
        advance();                          // 'is'
        ExpressionPtr right = parseBitwiseOr();
        expression = std::make_unique<BinaryExpression>(
            "not is", std::move(expression), std::move(right), operation.line,
            operation.column);
        return expression;
    }
    if (matchKeyword("is") || matchKeyword("isnt")) {
        const Token operation = previous();
        ExpressionPtr right = parseBitwiseOr();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), std::move(right),
            operation.line, operation.column);
        return expression;
    }
    while (match("==") || match("!=") || match("<") || match("<=") ||
           match(">") || match(">=")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseBitwiseOr(),
            operation.line, operation.column);
    }
    return expression;
}

// bitor / bitnor  (| and !| are the deprecated spellings)
ExpressionPtr Parser::parseBitwiseOr() {
    ExpressionPtr expression = parseBitwiseXor();
    while (matchKeyword("bitor") || matchKeyword("bitnor") || match("|") ||
           match("!|")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseBitwiseXor(),
            operation.line, operation.column);
    }
    return expression;
}

// bitxor / bitxnor  (^ and !^ are deprecated)
ExpressionPtr Parser::parseBitwiseXor() {
    ExpressionPtr expression = parseBitwiseAnd();
    while (matchKeyword("bitxor") || matchKeyword("bitxnor") || match("^") ||
           match("!^")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseBitwiseAnd(),
            operation.line, operation.column);
    }
    return expression;
}

// bitand / bitnand  (& and !& are deprecated)
ExpressionPtr Parser::parseBitwiseAnd() {
    ExpressionPtr expression = parseShift();
    while (matchKeyword("bitand") || matchKeyword("bitnand") || match("&") ||
           match("!&")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseShift(),
            operation.line, operation.column);
    }
    return expression;
}

// bitleft / bitright  (<< and >> are deprecated)
ExpressionPtr Parser::parseShift() {
    ExpressionPtr expression = parseArith();
    while (matchKeyword("bitleft") || matchKeyword("bitright") ||
           match("<<") || match(">>")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseArith(),
            operation.line, operation.column);
    }
    return expression;
}

// + -
ExpressionPtr Parser::parseArith() {
    ExpressionPtr expression = parseTerm();
    while (match("+") || match("-")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parseTerm(),
            operation.line, operation.column);
    }
    return expression;
}

// * / % /%
ExpressionPtr Parser::parseTerm() {
    ExpressionPtr expression = parsePower();
    while (match("*") || match("/") || match("%") || match("/%")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            operation.text, std::move(expression), parsePower(),
            operation.line, operation.column);
    }
    return expression;
}

// **  (right-associative)
ExpressionPtr Parser::parsePower() {
    ExpressionPtr expression = parseFactor();
    if (match("**")) {
        const Token operation = previous();
        expression = std::make_unique<BinaryExpression>(
            "**", std::move(expression), parsePower(), operation.line,
            operation.column);
    }
    return expression;
}

// Integer literals may be as large as 2^64-1: the unsigned memory accessors
// need the full range, and the reference (Python) has unbounded integers.
// A value that fits a signed 64-bit integer stays `int64_t`; a larger
// non-negative value becomes `UInt64Value`. Anything beyond 2^64-1 is an error
// rather than a silent wrap.
static Value integerLiteralValue(const std::string& text, const Token& token) {
    try {
        std::size_t consumed = 0;
        const long long value = std::stoll(text, &consumed);
        if (consumed == text.size()) {
            return static_cast<std::int64_t>(value);
        }
    } catch (const std::exception&) {
        // Fall through to the unsigned form.
    }
    if (!text.empty() && text[0] != '-') {
        try {
            std::size_t consumed = 0;
            const unsigned long long value = std::stoull(text, &consumed);
            if (consumed == text.size()) {
                return UInt64Value{static_cast<std::uint64_t>(value)};
            }
        } catch (const std::exception&) {
            // Fall through to the error below.
        }
    }
    throw SourceError("integer literal '" + text + "' is out of range",
                      token.line, token.column);
}

// unary + - bitnot  (~ is the deprecated spelling, highest precedence, recursive)
ExpressionPtr Parser::parseFactor() {
    if (match("+")) {
        return parseFactor();
    }
    if (match("-") || match("~") || matchKeyword("bitnot")) {
        const Token operation = previous();
        // Fold a leading '-' into the literal so that -9223372036854775808
        // (INT64_MIN, whose magnitude does not fit a signed 64-bit integer)
        // parses exactly, as it does in the reference.
        if (operation.text == "-" && check(TokenKind::Number)) {
            const std::string& text = current().text;
            if (text.find('.') == std::string::npos) {
                const Token number = advance();
                return std::make_unique<LiteralExpression>(
                    integerLiteralValue("-" + text, number));
            }
        }
        return std::make_unique<UnaryExpression>(
            operation.text, parseFactor(), operation.line, operation.column);
    }
    return parsePrimary();
}

ExpressionPtr Parser::parsePrimary() {
    const Token token = advance();
    if (token.kind == TokenKind::Identifier && token.text == "await") {
        return std::make_unique<AwaitExpression>(parsePrimary(), token.line,
                                                 token.column);
    }
    if (token.kind == TokenKind::Number) {
        if (token.text.find('.') != std::string::npos) {
            return std::make_unique<LiteralExpression>(
                std::stod(token.text));
        }
        return std::make_unique<LiteralExpression>(
            integerLiteralValue(token.text, token));
    }
    if (token.kind == TokenKind::String) {
        return std::make_unique<LiteralExpression>(token.text);
    }
    if (token.kind == TokenKind::Char) {
        return std::make_unique<LiteralExpression>(CharValue{token.text});
    }
    if (token.kind == TokenKind::InterpString) {
        return parseInterpString(token);
    }
    if (token.kind == TokenKind::Identifier) {
        if (token.text == "true") {
            return std::make_unique<LiteralExpression>(true);
        }
        if (token.text == "false") {
            return std::make_unique<LiteralExpression>(false);
        }
        if (token.text == "none") {
            return std::make_unique<LiteralExpression>(Value{});
        }
        if (token.text == "new") {
            const Token type =
                expect(TokenKind::Identifier, "expected type after 'new'");
            expectText("(", "expected '(' after type name");
            return std::make_unique<NewExpression>(
                type.text, parseArguments(), token.line, token.column);
        }
        if (token.text == "global" &&
            checkText(".") && peekAt(1).kind == TokenKind::Identifier) {
            const std::string bare = peekAt(1).text;
            fail("the 'global.' prefix is no longer supported; use '" + bare +
                     "' instead",
                 token);
        }
        // Typed exists check: `int age exists`
        if (isTypeName(token) && current().kind == TokenKind::Identifier &&
            peekAt(1).kind == TokenKind::Identifier && peekAt(1).text == "exists") {
            const Token name = advance();
            advance(); // consume 'exists'
            return std::make_unique<ExistsExpression>(token.text, name.text, token.line, token.column);
        }
        // Untyped exists check: `age exists`
        if (current().kind == TokenKind::Identifier && current().text == "exists") {
            if (isTypeName(token)) {
                fail("expected variable name in typed exists check (use '<type> <name> exists')", current());
            }
            advance(); // consume 'exists'
            return std::make_unique<ExistsExpression>("", token.text, token.line, token.column);
        }
        auto expr = parsePostfix(
            std::make_unique<VariableExpression>(token.text, token.line,
                                                  token.column),
            token);
        if (current().kind == TokenKind::Identifier && current().text == "exists") {
            advance(); // consume 'exists'
            return std::make_unique<ExistsExpression>(std::move(expr), token.line, token.column);
        }
        return expr;
    }
    if (token.text == "(") {
        if (checkText(")")) {
            advance();
            return std::make_unique<TupleLiteralExpression>(
                std::vector<ExpressionPtr>{});
        }
        if (isTypeName(current()) && peekAt(1).kind != TokenKind::End) {
            std::vector<ExpressionPtr> elements;
            elements.push_back(parseTypedElement());
            while (match(",")) {
                if (checkText(")")) {
                    break;
                }
                elements.push_back(parseTypedElement());
            }
            expectText(")", "expected ')' after tuple");
            return std::make_unique<TupleLiteralExpression>(
                std::move(elements));
        }
        ExpressionPtr first = parseExpression();
        if (match(",")) {
            std::vector<ExpressionPtr> elements;
            elements.push_back(std::move(first));
            while (!checkText(")")) {
                elements.push_back(parseExpression());
                if (!match(",")) {
                    break;
                }
            }
            expectText(")", "expected ')' after tuple");
            return std::make_unique<TupleLiteralExpression>(
                std::move(elements));
        }
        expectText(")", "expected ')' after expression");
        return first;
    }
    if (token.text == "[") {
        std::vector<ExpressionPtr> elements;
        if (!checkText("]")) {
            for (;;) {
                if (isTypeName(current())) {
                    elements.push_back(parseTypedElement());
                } else {
                    elements.push_back(parseExpression());
                }
                if (!match(",")) {
                    break;
                }
            }
        }
        expectText("]", "expected ']' after list literal");
        return std::make_unique<ListLiteralExpression>(std::move(elements));
    }
    if (token.text == "{") {
        std::vector<VarGroupFieldInit> fields;
        while (!checkText("}")) {
            bool constant = false;
            if (checkText("const")) {
                constant = true;
                advance();
            }
            const std::string type = parseTypeName("expected dict field type");
            const Token name =
                expect(TokenKind::Identifier, "expected dict field name");
            expectText("=", "expected '=' after dict field name");
            fields.push_back(
                {type, name.text, parseExpression(), constant});
            if (!match(",")) {
                match(";");
                if (!checkText("}")) {
                    fail("expected ',' or ';' between dict fields",
                         current());
                }
            }
        }
        expectText("}", "expected '}' after dict literal");
        return std::make_unique<VarGroupLiteralExpression>(std::move(fields));
    }
    fail("expected an expression", token);
}

ExpressionPtr Parser::parseTypedElement() {
    const std::string type = parseTypeName("expected element type");
    if (checkText(",") || checkText("]") || checkText(")")) {
        fail("expected value after element type", current());
    }
    return std::make_unique<TypeCoerceExpression>(parseFactor(), type);
}

ExpressionPtr Parser::parsePostfix(ExpressionPtr expression,
                                   const Token& start) {
    while (true) {
        // Exists checks
        if (auto* var = dynamic_cast<VariableExpression*>(expression.get())) {
            // Untyped: `age exists`
            if (current().kind == TokenKind::Identifier && current().text == "exists") {
                if (isTypeName(Token{TokenKind::Identifier, var->name(), start.line, start.column, static_cast<std::size_t>(start.column) + var->name().size()})) {
                    fail("expected variable name in typed exists check (use '<type> <name> exists')", current());
                }
                const Token existsTok = advance();
                expression = std::make_unique<ExistsExpression>("", var->name(), existsTok.line, existsTok.column);
                continue;
            }
            // Typed: `int age exists` (type name was parsed as variable)
            if (isTypeName(Token{TokenKind::Identifier, var->name(), start.line, start.column, static_cast<std::size_t>(start.column) + var->name().size()}) &&
                current().kind == TokenKind::Identifier &&
                peekAt(1).kind == TokenKind::Identifier && peekAt(1).text == "exists") {
                const Token nameTok = advance();
                const Token existsTok = advance();
                expression = std::make_unique<ExistsExpression>(var->name(), nameTok.text, existsTok.line, existsTok.column);
                continue;
            }
        }
        if (match("(")) {
            auto* variable = dynamic_cast<VariableExpression*>(expression.get());
            if (variable != nullptr) {
                std::vector<ExpressionPtr> arguments =
                    parseArguments();
                expression = std::make_unique<CallExpression>(
                    variable->name(), std::move(arguments), start.line,
                    start.column);
                continue;
            }
            std::function<bool(const Expression&, std::string&)> qualify =
                [&](const Expression& node, std::string& result) {
                    if (const auto* root =
                            dynamic_cast<const VariableExpression*>(&node)) {
                        result = root->name();
                        return true;
                    }
                    const auto* access =
                        dynamic_cast<const DotAccessExpression*>(&node);
                    if (access == nullptr || !qualify(access->object(), result)) {
                        return false;
                    }
                    result += "." + access->fieldName();
                    return true;
                };
            std::string qualified;
            if (!qualify(*expression, qualified) ||
                (qualified.rfind("global.", 0) != 0 &&
                 qualified.rfind("local.", 0) != 0)) {
                fail("only named functions can be called directly", current());
            }
            std::vector<ExpressionPtr> arguments =
                parseArguments();
            expression = std::make_unique<CallExpression>(
                std::move(qualified), std::move(arguments), start.line,
                start.column);
            continue;
        }
        if (!match(".")) {
            break;
        }
        const Token field =
            expect(TokenKind::Identifier, "expected name after '.'");
        if (match("(")) {
            // Windows API namespace: `winAPI.getProcessId(...)` folds to the
            // flat call name "winAPI.getProcessId" for builtin dispatch.
            if (const auto* receiver =
                    dynamic_cast<const VariableExpression*>(expression.get());
                receiver != nullptr && isWinApiPrefix(receiver->name())) {
                expression = std::make_unique<CallExpression>(
                    receiver->name() + "." + field.text,
                    parseArguments(), start.line, start.column);
                continue;
            }
            std::function<bool(const Expression&, std::string&)> qualify =
                [&](const Expression& node, std::string& result) {
                    if (const auto* root =
                            dynamic_cast<const VariableExpression*>(&node)) {
                        result = root->name();
                        return true;
                    }
                    const auto* access =
                        dynamic_cast<const DotAccessExpression*>(&node);
                    if (access == nullptr || !qualify(access->object(), result)) {
                        return false;
                    }
                    result += "." + access->fieldName();
                    return true;
                };
            std::string qualified;
            if (qualify(*expression, qualified) &&
                (qualified == "global" || qualified == "local" ||
                 qualified.rfind("global.", 0) == 0 ||
                 qualified.rfind("local.", 0) == 0)) {
                qualified += "." + field.text;
                expression = std::make_unique<CallExpression>(
                    std::move(qualified), parseArguments(), start.line,
                    start.column);
            } else {
                expression = std::make_unique<MethodCallExpression>(
                    std::move(expression), field.text, parseArguments(),
                    start.line, start.column);
            }
        } else {
            expression = std::make_unique<DotAccessExpression>(
                std::move(expression), field.text, start.line, start.column);
        }
    }
    return expression;
}

bool Parser::check(TokenKind kind) const { return current().kind == kind; }

bool Parser::checkText(const std::string& text) const {
    return current().text == text;
}

bool Parser::checkKeyword(const std::string& text) const {
    return current().kind == TokenKind::Identifier && current().text == text;
}

bool Parser::match(const std::string& text) {
    if (current().kind != TokenKind::Symbol || !checkText(text)) {
        return false;
    }
    advance();
    return true;
}

bool Parser::matchKeyword(const std::string& text) {
    if (!checkKeyword(text)) {
        return false;
    }
    advance();
    return true;
}

Token Parser::expect(TokenKind kind, const std::string& message) {
    if (!check(kind)) {
        fail(message, current());
    }
    return advance();
}

Token Parser::expectText(const std::string& text, const std::string& message) {
    if (!checkText(text)) {
        fail(message, current());
    }
    return advance();
}

const Token& Parser::current() const { return tokens_[index_]; }

const Token& Parser::peekAt(std::size_t offset) const {
    const std::size_t position = index_ + offset;
    if (position >= tokens_.size()) {
        return tokens_.back();
    }
    return tokens_[position];
}

const Token& Parser::previous() const { return tokens_[index_ - 1]; }

Token Parser::advance() {
    const Token token = current();
    if (!check(TokenKind::End)) {
        ++index_;
    }
    return token;
}

void Parser::warn(const std::string& message, const Token& token) const {
    ++warningCount_;
    if (!sourcePath_.empty()) {
        std::cerr << sourcePath_ << ':';
    }
    std::cerr << token.line << ':' << token.column << ": "
              << platform::paintText(
                     "warning[" + displayCode(diagnosticCodeForMessage(message)) + "]",
                     "33", platform::colorEnabled(stderr))
              << ": " << message << '\n';
}

void Parser::fail(const std::string& message, const Token& token) const {
    throw SourceError(message, token.line, token.column);
}

} // namespace lynxer
