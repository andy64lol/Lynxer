#pragma once

// Stable numeric diagnostic codes (LE### errors, LW### warnings). Generated from
// lynxer/errorcodes.txt by scripts/gen-error-codes.py.
// The named codes in error.hpp remain the primary category names;
// these numbers give each diagnostic a short, greppable identifier.
// Both spellings work in `catch` for error codes, e.g. catch (LE001) and
// catch (binaryOperatorUnsupported).

#include <string>

namespace lynxer {

inline const char* leCodeFor(const std::string& name) {
    if (name == "binaryOperatorUnsupported") return "LE001";
    if (name == "charEscapeCharacterUnknown") return "LE002";
    if (name == "charEscapeUnterminated") return "LE003";
    if (name == "charLengthInvalid") return "LE004";
    if (name == "charUnterminated") return "LE005";
    if (name == "characterUnexpected") return "LE006";
    if (name == "classUnknown") return "LE007";
    if (name == "commentMultilineUnterminated") return "LE008";
    if (name == "deprecatedClassDeclaration") return "LW001";
    if (name == "deprecatedFunctionDeclaration") return "LW002";
    if (name == "deprecatedGlobalPrefix") return "LW003";
    if (name == "deprecatedOperator") return "LW004";
    if (name == "deprecatedTupleCoercion") return "LW005";
    if (name == "deprecatedWinApiBuiltin") return "LW006";
    if (name == "divisionByZero") return "LE009";
    if (name == "fieldAccessOnNone") return "LE010";
    if (name == "fieldUnknown") return "LE011";
    if (name == "foreverMissingBreak") return "LE012";
    if (name == "functionDuplicated") return "LE013";
    if (name == "functionUnknown") return "LE014";
    if (name == "integerLiteralOutOfRange") return "LE015";
    if (name == "iterateCountInvalid") return "LE016";
    if (name == "lintConversionMayLoseInformation") return "LW007";
    if (name == "lintTypeMismatch") return "LE017";
    if (name == "lintUnreachableStatement") return "LW008";
    if (name == "lintUnusedParameter") return "LW009";
    if (name == "lintUnusedVariable") return "LW010";
    if (name == "macroBodyExpected") return "LE018";
    if (name == "macroCodeblockUnterminated") return "LE019";
    if (name == "macroDeclarationExpected") return "LE020";
    if (name == "macroDuplicated") return "LE021";
    if (name == "macroExpansionLimitExceeded") return "LE022";
    if (name == "macroImportDuplicated") return "LE023";
    if (name == "macroInvocationUnterminated") return "LE024";
    if (name == "macroUnknown") return "LE025";
    if (name == "mainFunctionMissing") return "LE026";
    if (name == "methodUnknown") return "LE027";
    if (name == "moduleNameMissing") return "LE028";
    if (name == "moduleNotFound") return "LE029";
    if (name == "nameDuplicated") return "LE030";
    if (name == "nameUnknown") return "LE031";
    if (name == "nativeModuleLifecycleFailure") return "LE032";
    if (name == "nativeModuleLoadFailed") return "LE033";
    if (name == "nativeValueInvalid") return "LE034";
    if (name == "nativeValueNestingExceeded") return "LE035";
    if (name == "nativeValueResultNull") return "LE036";
    if (name == "nativeValueTooManyItems") return "LE037";
    if (name == "nativeValueTypeTagUnknown") return "LE038";
    if (name == "nativeValueTypeUnsupported") return "LE039";
    if (name == "numericValueExpected") return "LE040";
    if (name == "parameterExpected") return "LE041";
    if (name == "parserExpected") return "LE042";
    if (name == "rangeStepZero") return "LE043";
    if (name == "rangeTypeInvalid") return "LE044";
    if (name == "runtimeError") return "LE045";
    if (name == "setupFunctionMissing") return "LW011";
    if (name == "stringEscapeCharacterUnknown") return "LE046";
    if (name == "stringEscapeUnterminated") return "LE047";
    if (name == "stringUnterminated") return "LE048";
    if (name == "structHasNoField") return "LE049";
    if (name == "typeDuplicated") return "LE050";
    if (name == "typeUnknown") return "LE051";
    if (name == "unaryNumberRequired") return "LE052";
    if (name == "unaryOperatorUnsupported") return "LE053";
    if (name == "valueNotCallable") return "LE054";
    if (name == "valueTypeMismatch") return "LE055";
    if (name == "variableUnknown") return "LE056";
    if (name == "winApiCallFailed") return "LE057";
    if (name == "winApiFunctionUnknown") return "LE058";
    if (name == "winApiHandleInvalid") return "LE059";
    if (name == "winApiHostOnly") return "LE060";
    if (name == "winApiTestFailed") return "LE061";
    if (name == "winApiTimeout") return "LE062";
    if (name == "winApiUnavailable") return "LE063";
    return "LE000";
}

inline std::string namedCodeFor(const std::string& code) {
    if (code == "LE001") return "binaryOperatorUnsupported";
    if (code == "LE002") return "charEscapeCharacterUnknown";
    if (code == "LE003") return "charEscapeUnterminated";
    if (code == "LE004") return "charLengthInvalid";
    if (code == "LE005") return "charUnterminated";
    if (code == "LE006") return "characterUnexpected";
    if (code == "LE007") return "classUnknown";
    if (code == "LE008") return "commentMultilineUnterminated";
    if (code == "LW001") return "deprecatedClassDeclaration";
    if (code == "LW002") return "deprecatedFunctionDeclaration";
    if (code == "LW003") return "deprecatedGlobalPrefix";
    if (code == "LW004") return "deprecatedOperator";
    if (code == "LW005") return "deprecatedTupleCoercion";
    if (code == "LW006") return "deprecatedWinApiBuiltin";
    if (code == "LE009") return "divisionByZero";
    if (code == "LE010") return "fieldAccessOnNone";
    if (code == "LE011") return "fieldUnknown";
    if (code == "LE012") return "foreverMissingBreak";
    if (code == "LE013") return "functionDuplicated";
    if (code == "LE014") return "functionUnknown";
    if (code == "LE015") return "integerLiteralOutOfRange";
    if (code == "LE016") return "iterateCountInvalid";
    if (code == "LW007") return "lintConversionMayLoseInformation";
    if (code == "LE017") return "lintTypeMismatch";
    if (code == "LW008") return "lintUnreachableStatement";
    if (code == "LW009") return "lintUnusedParameter";
    if (code == "LW010") return "lintUnusedVariable";
    if (code == "LE018") return "macroBodyExpected";
    if (code == "LE019") return "macroCodeblockUnterminated";
    if (code == "LE020") return "macroDeclarationExpected";
    if (code == "LE021") return "macroDuplicated";
    if (code == "LE022") return "macroExpansionLimitExceeded";
    if (code == "LE023") return "macroImportDuplicated";
    if (code == "LE024") return "macroInvocationUnterminated";
    if (code == "LE025") return "macroUnknown";
    if (code == "LE026") return "mainFunctionMissing";
    if (code == "LE027") return "methodUnknown";
    if (code == "LE028") return "moduleNameMissing";
    if (code == "LE029") return "moduleNotFound";
    if (code == "LE030") return "nameDuplicated";
    if (code == "LE031") return "nameUnknown";
    if (code == "LE032") return "nativeModuleLifecycleFailure";
    if (code == "LE033") return "nativeModuleLoadFailed";
    if (code == "LE034") return "nativeValueInvalid";
    if (code == "LE035") return "nativeValueNestingExceeded";
    if (code == "LE036") return "nativeValueResultNull";
    if (code == "LE037") return "nativeValueTooManyItems";
    if (code == "LE038") return "nativeValueTypeTagUnknown";
    if (code == "LE039") return "nativeValueTypeUnsupported";
    if (code == "LE040") return "numericValueExpected";
    if (code == "LE041") return "parameterExpected";
    if (code == "LE042") return "parserExpected";
    if (code == "LE043") return "rangeStepZero";
    if (code == "LE044") return "rangeTypeInvalid";
    if (code == "LE045") return "runtimeError";
    if (code == "LW011") return "setupFunctionMissing";
    if (code == "LE046") return "stringEscapeCharacterUnknown";
    if (code == "LE047") return "stringEscapeUnterminated";
    if (code == "LE048") return "stringUnterminated";
    if (code == "LE049") return "structHasNoField";
    if (code == "LE050") return "typeDuplicated";
    if (code == "LE051") return "typeUnknown";
    if (code == "LE052") return "unaryNumberRequired";
    if (code == "LE053") return "unaryOperatorUnsupported";
    if (code == "LE054") return "valueNotCallable";
    if (code == "LE055") return "valueTypeMismatch";
    if (code == "LE056") return "variableUnknown";
    if (code == "LE057") return "winApiCallFailed";
    if (code == "LE058") return "winApiFunctionUnknown";
    if (code == "LE059") return "winApiHandleInvalid";
    if (code == "LE060") return "winApiHostOnly";
    if (code == "LE061") return "winApiTestFailed";
    if (code == "LE062") return "winApiTimeout";
    if (code == "LE063") return "winApiUnavailable";
    return code;
}

// True when either spelling refers to the same diagnostic category.
inline bool diagnosticCodesMatch(const std::string& left,
                                 const std::string& right) {
    return namedCodeFor(left) == namedCodeFor(right);
}

inline bool isKnownDiagnosticCode(const std::string& name) {
    return std::string(leCodeFor(name)) != "LE000" || name == "LE000";
}

inline std::string displayCode(const std::string& name) {
    const std::string mapped = leCodeFor(name);
    if (mapped == "LE000" && name != "LE000") {
        // Custom/user code (e.g. GE001) is displayed as-is; unknown
        // fallback diagnostic names keep the LE000 prefix.
        bool userCode = !name.empty();
        for (char c : name) { if (!( (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') )) { userCode = false; break; } }
        if (userCode) return name;
        return std::string("LE000 ") + name;
    }
    return mapped + " " + name;
}

} // namespace lynxer
